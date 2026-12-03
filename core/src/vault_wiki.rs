//! Wiki mode on [`NoteVault`]. This file reads the declaration in
//! `.kimun/wiki.toml`. It also holds the four wiki operations: init, stamp,
//! catalogue and check. The public types and pure helpers are in `wiki.rs`.

use std::collections::{BTreeMap, HashSet};

use crate::error::{FSError, VaultError};
use crate::nfs::wiki_declaration::{
    self, PROP_DESCRIPTION, PROP_GENERATED, PROP_SOURCES, PROP_TYPE,
};
use crate::nfs::{self, VaultPath};
use crate::note::content_extractor::wikilink_targets;
use crate::note::link_target::percent_decode;
use crate::note::properties::{FrontmatterError, NoteProperties, YamlNode};
use crate::note::property_keys_match;
use crate::note::{FrontmatterFormat, LinkType, NoteDetails, PropertyEntry, PropertyValue};
use crate::wiki::{
    body_hash, clip_title, log_template, schema_template, source_slug, with_heading,
    with_log_entry, CATALOGUE_CAP, CATALOGUE_DESCRIPTION_CHARS, OVERVIEW_SAMPLE_TITLES, SOURCE_URL,
};
use crate::wiki_okf::{
    generated_node, has_uri_scheme, is_reserved_note, is_stale, okf_link_path, page_title,
    read_generated, read_sources, resolve_resource, source_id, GeneratedAt, INDEX_NOTE, LOG_NOTE,
};
use crate::{
    Catalogue, CatalogueEntry, CatalogueGroup, CatalogueView, DeclarationChange, LinkResolution,
    NoteVault, RenameOutcome, ResultType, SaveSourceRequest, SkippedSource, StampReport,
    VaultBrowseOptionsBuilder, WikiDeclaration, WikiDeclarationKey, WikiFinding, WikiInitEntry,
    WikiInitOptions, WikiInitReport, WikiReport, WikiRule,
};

const CONTENT_HASH: &str = "content_hash";
const DECLARATION_LABEL: &str = ".kimun/wiki.toml";
const INGESTED_AT: &str = "ingested_at";
const CONTENT_TYPE: &str = "content_type";

impl NoteVault {
    /// The vault's wiki declaration, or `None` when the vault is not a wiki.
    /// A file that does not parse, or breaks a declaration rule, gives
    /// `InvalidWikiDeclaration`.
    pub async fn wiki_declaration(&self) -> Result<Option<WikiDeclaration>, VaultError> {
        let declaration = match wiki_declaration::read_wiki_declaration(self.workspace_path()).await
        {
            Ok(d) => d,
            Err(FSError::SerializationError(message)) => {
                return Err(invalid(message));
            }
            Err(e) => return Err(e.into()),
        };
        if let Some(d) = &declaration {
            d.validate().map_err(invalid)?;
        }
        Ok(declaration)
    }

    /// Sets up a wiki. It never overwrites a note it did not generate, with
    /// one exception: it rewrites the index files, the root `index.md` too,
    /// and backs up each existing one first. When a declaration exists, it
    /// keeps it, ignores `options`, and creates only the folders and notes the
    /// declaration names that are missing. Otherwise it checks the new
    /// declaration, writes it, and creates the two folders, the schema note
    /// and the log note. Either way it then writes the index files, so a new
    /// wiki starts with its root `index.md`.
    pub async fn wiki_init(&self, options: WikiInitOptions) -> Result<WikiInitReport, VaultError> {
        self.wiki_init_on(options, chrono::Local::now().date_naive())
            .await
    }

    /// [`Self::wiki_init`] with `today` as the day in the new log note.
    pub(crate) async fn wiki_init_on(
        &self,
        options: WikiInitOptions,
        today: chrono::NaiveDate,
    ) -> Result<WikiInitReport, VaultError> {
        let mut report = WikiInitReport::default();
        let declaration = match self.wiki_declaration().await? {
            Some(d) => {
                report.entries.push(WikiInitEntry {
                    what: DECLARATION_LABEL.to_string(),
                    created: false,
                });
                d
            }
            None => {
                let defaults = WikiDeclaration::defaults();
                let d = WikiDeclaration::with_folders(
                    &options.sources.unwrap_or_else(|| defaults.sources_path()),
                    &options.wiki.unwrap_or_else(|| defaults.wiki_path()),
                );
                d.validate().map_err(invalid)?;
                wiki_declaration::write_wiki_declaration(self.workspace_path(), &d).await?;
                report.entries.push(WikiInitEntry {
                    what: DECLARATION_LABEL.to_string(),
                    created: true,
                });
                d
            }
        };
        self.ensure_wiki_layout(&declaration, today, &mut report)
            .await?;
        Ok(report)
    }

    /// Sets the wiki declaration to `declaration`, from a settings screen.
    /// Unlike [`Self::wiki_init`] it replaces an existing declaration. It
    /// checks the declaration, cleans the property list, creates the folders
    /// and notes that are missing, and writes `.kimun/wiki.toml` last. It
    /// never reads the old file, so a broken file can be replaced. It never
    /// moves, renames or deletes a folder or a note, except that it rewrites
    /// the index files as [`Self::wiki_init`] does, with a backup of each
    /// existing one. When a step fails, the old file is not changed.
    pub async fn wiki_configure(
        &self,
        declaration: WikiDeclaration,
    ) -> Result<WikiInitReport, VaultError> {
        let mut declaration = declaration;
        let mut properties: Vec<String> = Vec::new();
        for name in &declaration.required_properties {
            if name.trim().is_empty() {
                continue;
            }
            let key = Self::property_key(name)?;
            if !properties.iter().any(|p| property_keys_match(p, &key)) {
                properties.push(key);
            }
        }
        declaration.required_properties = properties;
        declaration.validate().map_err(invalid)?;
        let mut report = WikiInitReport::default();
        let today = chrono::Local::now().date_naive();
        self.ensure_wiki_layout(&declaration, today, &mut report)
            .await?;
        wiki_declaration::write_wiki_declaration(self.workspace_path(), &declaration).await?;
        Ok(report)
    }

    /// Creates the sources and wiki folders and the schema and log notes
    /// that are missing, and adds one report entry for each. It keeps what
    /// exists. `create_note` makes the parent folder of a note. Then it
    /// writes the index files and adds one entry for the root index.
    async fn ensure_wiki_layout(
        &self,
        declaration: &WikiDeclaration,
        today: chrono::NaiveDate,
        report: &mut WikiInitReport,
    ) -> Result<(), VaultError> {
        // The wiki folder first: the sources folder may sit inside it.
        for folder in [declaration.wiki_path(), declaration.sources_path()] {
            let created = match self.create_directory(&folder).await {
                Ok(_) => true,
                // A plain file in the way also reads as "exists". It is not a
                // folder, so it is an error. Never report it as kept.
                Err(VaultError::DirectoryExists { .. })
                    if nfs::is_directory(self.workspace_path(), &folder).await? =>
                {
                    false
                }
                Err(e) => return Err(e),
            };
            report.entries.push(WikiInitEntry {
                what: format!("folder {folder}"),
                created,
            });
        }
        let notes = [
            (declaration.schema_path(), schema_template(declaration)),
            (declaration.log_path(), log_template(today)),
        ];
        for (path, text) in notes {
            let created = match self.create_note(&path, text).await {
                Ok(_) => true,
                Err(VaultError::NoteExists { .. }) => false,
                Err(e) => return Err(e),
            };
            report.entries.push(WikiInitEntry {
                what: format!("note {path}"),
                created,
            });
        }
        // The root index makes the new wiki a conformant OKF bundle at once.
        let index = self.write_index_files(declaration, true).await?;
        let root = declaration
            .wiki_path()
            .append(&VaultPath::note_path_from(INDEX_NOTE));
        report.entries.push(WikiInitEntry {
            created: index.written.iter().any(|p| p.is_like(&root)),
            what: format!("note {root}"),
        });
        Ok(())
    }

    /// Saves `request` as a new, stamped note in the sources folder. The path
    /// is the folder plus the local day and a slug of the title. When that
    /// name is taken, a free one is picked. The note gets `source_url`,
    /// `ingested_at`, `content_type` and `content_hash`, so `wiki check` finds
    /// it stamped and unmodified. Source protection allows this, because the
    /// note is new. It returns the path used. Without a declaration it gives
    /// `WikiNotDeclared`. This makes no network call. It only saves the text
    /// it gets.
    pub async fn save_source(&self, request: &SaveSourceRequest) -> Result<VaultPath, VaultError> {
        self.save_source_on(chrono::Local::now().date_naive(), request)
            .await
    }

    /// [`Self::save_source`] with `today` as the day in the path and in
    /// `ingested_at`.
    pub(crate) async fn save_source_on(
        &self,
        today: chrono::NaiveDate,
        request: &SaveSourceRequest,
    ) -> Result<VaultPath, VaultError> {
        let declaration = self
            .wiki_declaration()
            .await?
            .ok_or(VaultError::WikiNotDeclared)?;
        let title = clip_title(request.title.as_deref(), &request.url, "source");
        let slug = source_slug(&title, &request.url);
        let name = VaultPath::note_path_from(format!("{}-{slug}", today.format("%Y-%m-%d")));
        let path = declaration.sources_path().append(&name);

        let body = with_heading(&request.markdown, &title);
        // The hash covers the text below the frontmatter. Build the block
        // with a placeholder, hash the whole text, then build it again with
        // the real hash. A body that starts with `---` is read as body, as
        // the block is closed before it.
        let with_hash = |hash: &str| -> Result<String, VaultError> {
            let mut text = String::new();
            let values = [
                (SOURCE_URL, PropertyValue::Text(request.url.clone())),
                (INGESTED_AT, PropertyValue::Date(today)),
                (
                    CONTENT_TYPE,
                    PropertyValue::Text(request.content_type.clone()),
                ),
                (CONTENT_HASH, PropertyValue::Text(hash.to_string())),
            ];
            for (key, value) in &values {
                text = NoteProperties::new(&text, FrontmatterFormat::Yaml)
                    .set(key, value)
                    .map_err(|e| Self::frontmatter_error(&path, key, e))?;
            }
            Ok(text)
        };
        let hash = body_hash(&format!("{}{body}", with_hash(&"0".repeat(16))?));
        let text = format!("{}{body}", with_hash(&hash)?);
        self.create_note_avoiding_conflicts(&path, text).await
    }

    /// Stamps every source that has no `content_hash`: sets `content_hash` to
    /// the hash of its body and, when `ingested_at` is absent, sets it to the
    /// local day. It writes past source protection and backs up first. Sources
    /// that already have a `content_hash` are left alone. A source whose
    /// frontmatter does not parse is left alone and listed in `skipped`.
    pub async fn wiki_stamp(&self) -> Result<StampReport, VaultError> {
        // The local day, not the UTC day. An agent writes `updated` with the
        // local date. A UTC date can be one day ahead in the evening west of
        // UTC, and then every page that cites the source looks stale.
        self.wiki_stamp_on(chrono::Local::now().date_naive()).await
    }

    /// [`Self::wiki_stamp`] with `today` as the ingest date.
    pub(crate) async fn wiki_stamp_on(
        &self,
        today: chrono::NaiveDate,
    ) -> Result<StampReport, VaultError> {
        let declaration = self
            .wiki_declaration()
            .await?
            .ok_or(VaultError::WikiNotDeclared)?;
        let mut report = StampReport::default();
        for path in self.notes_under(&declaration.sources_path()).await? {
            match self.stamp_note(&path, today).await? {
                Stamp::Written => report.stamped.push(path),
                Stamp::AlreadyStamped => {}
                Stamp::BrokenFrontmatter => report.skipped.push(SkippedSource {
                    path,
                    reason: "The frontmatter does not parse. Fix it by hand, then stamp again."
                        .to_string(),
                }),
                Stamp::Uneditable(key) => report.skipped.push(SkippedSource {
                    path,
                    reason: format!(
                        "The frontmatter cannot be edited to add {key}. Rewrite it as plain key: value lines, then stamp again."
                    ),
                }),
            }
        }
        // Stamping changes sources only, so the refresh writes nothing.
        self.wiki_refresh_index(&report.stamped).await?;
        Ok(report)
    }

    /// The wiki catalogue. The log and schema notes are left out.
    ///
    /// With a `group` folder, the result is that group's pages without the
    /// group page. Without one, it is every page. Either way `total` counts
    /// the pages and `entries` keeps the first `limit`. Without a `group`
    /// and with more pages than `limit`, the result is an overview of the
    /// groups instead, unless the pages form one group only: then it is
    /// the first `limit` pages, as an overview of one group says nothing.
    pub async fn wiki_catalogue(
        &self,
        group: Option<&VaultPath>,
        limit: usize,
    ) -> Result<CatalogueView, VaultError> {
        let declaration = self
            .wiki_declaration()
            .await?
            .ok_or(VaultError::WikiNotDeclared)?;
        let wiki = declaration.wiki_path();
        let mut pages = self.wiki_pages(&declaration).await?;
        if let Some(group) = group {
            pages.retain(|p| group_folder_of(&wiki, p).is_like(group) && !is_group_page(&wiki, p));
        } else if pages.len() > limit {
            let mut folders = pages.iter().map(|p| group_folder_of(&wiki, p).canonical());
            let first = folders.next();
            if folders.any(|f| Some(&f) != first.as_ref()) {
                return self.catalogue_overview(&wiki, pages).await;
            }
        }
        let total = pages.len();
        let mut entries = Vec::new();
        for path in pages.into_iter().take(limit) {
            let group = group_folder_of(&wiki, &path);
            let (title, properties) = self.title_and_properties(&path).await?;
            entries.push(CatalogueEntry {
                title,
                description: text_property(&properties, PROP_DESCRIPTION),
                page_type: text_property(&properties, PROP_TYPE),
                group,
                path,
            });
        }
        Ok(CatalogueView::Pages(Catalogue { entries, total }))
    }

    /// The overview of `pages`, which are sorted by path.
    async fn catalogue_overview(
        &self,
        wiki: &VaultPath,
        pages: Vec<VaultPath>,
    ) -> Result<CatalogueView, VaultError> {
        let total = pages.len();
        let mut folders: BTreeMap<VaultPath, Vec<VaultPath>> = BTreeMap::new();
        let mut group_pages: BTreeMap<VaultPath, VaultPath> = BTreeMap::new();
        for page in pages {
            let folder = group_folder_of(wiki, &page);
            if is_group_page(wiki, &page) {
                folders.entry(folder.clone()).or_default();
                group_pages.insert(folder, page);
            } else {
                folders.entry(folder).or_default().push(page);
            }
        }
        let mut groups = Vec::new();
        for (folder, members) in folders {
            let group_page = group_pages.remove(&folder);
            let mut description = None;
            if let Some(page) = &group_page {
                let (_, properties) = self.title_and_properties(page).await?;
                description = text_property(&properties, PROP_DESCRIPTION);
            }
            let mut sample_titles = Vec::new();
            if description.is_none() {
                for page in members.iter().take(OVERVIEW_SAMPLE_TITLES) {
                    sample_titles.push(self.title_and_properties(page).await?.0);
                }
            }
            groups.push(CatalogueGroup {
                folder,
                group_page,
                description,
                pages: members.len(),
                sample_titles,
            });
        }
        Ok(CatalogueView::Overview { groups, total })
    }

    /// The title of a note and its frontmatter properties.
    pub(crate) async fn title_and_properties(
        &self,
        path: &VaultPath,
    ) -> Result<(String, Vec<PropertyEntry>), VaultError> {
        let text = self.get_note_text(path).await?;
        let properties = NoteDetails::properties_of(text.clone());
        Ok((page_title(&text, path), properties))
    }

    /// Checks the vault against the wiki rules. It makes no change.
    ///
    /// With a declaration, the declaration gets the sources folder and log
    /// name rules, the wiki pages get the orphan, link, wikilink, required
    /// property, `type`, `generated`, `sources` and stale page rules, the
    /// sources get the `content_hash` rules, and the index files get the
    /// stale index rule. Without one, every note outside the journal and
    /// inbox folders gets the orphan and link rules.
    /// Findings sort by rule, then by path.
    pub async fn wiki_check(&self) -> Result<WikiReport, VaultError> {
        let declaration = self.wiki_declaration().await?;
        let mut findings = Vec::new();
        let mut notes_checked = 0;
        match &declaration {
            Some(d) => {
                check_declaration(d, &mut findings);
                let wiki = d.wiki_path();
                let mut groups: BTreeMap<VaultPath, (usize, bool)> = BTreeMap::new();
                for path in self.wiki_pages(d).await? {
                    let page = self.load_note(&path).await?;
                    let group_page = is_group_page(&wiki, &path);
                    let links = self.check_links(&page, true, &mut findings).await?;
                    check_wikilinks(&page, &mut findings);
                    let kind = if group_page {
                        PageKind::Group
                    } else if is_parent_page(&wiki, &path, &links.targets) {
                        PageKind::Parent
                    } else {
                        PageKind::Plain
                    };
                    if kind == PageKind::Plain && !links.linked_from_another {
                        findings.push(orphan(&path));
                    }
                    self.check_page(d, &page, kind, &mut findings).await?;
                    notes_checked += 1;
                    let folder = group_folder_of(&wiki, &path);
                    let (size, has_group_page) = groups.entry(folder).or_default();
                    if group_page {
                        *has_group_page = true;
                    } else {
                        *size += 1;
                    }
                }
                for (folder, (size, has_group_page)) in groups {
                    if size > CATALOGUE_CAP {
                        findings.push(finding(
                            WikiRule::CatalogueTooLarge,
                            &folder,
                            format!(
                                "The group has {size} pages, and the catalogue lists at most {CATALOGUE_CAP}. Split it into folders."
                            ),
                        ));
                    }
                    if folder != wiki && !has_group_page {
                        findings.push(finding(
                            WikiRule::MissingGroupPage,
                            &folder,
                            "The folder has no group page. Add a note with the folder's name and a description.".to_string(),
                        ));
                    }
                }
                for path in self.notes_under(&d.sources_path()).await? {
                    self.check_source(&path, &mut findings).await?;
                    notes_checked += 1;
                }
                self.check_index_files(d, &mut findings).await?;
            }
            None => {
                for path in self.notes_under(&VaultPath::root()).await? {
                    if self.journal_path.is_ancestor_of(&path)
                        || self.inbox_path.is_ancestor_of(&path)
                    {
                        continue;
                    }
                    let note = self.load_note(&path).await?;
                    if !self
                        .check_links(&note, false, &mut findings)
                        .await?
                        .linked_from_another
                    {
                        findings.push(orphan(&path));
                    }
                    notes_checked += 1;
                }
            }
        }
        findings.sort_by(|a, b| (a.rule, &a.path).cmp(&(b.rule, &b.path)));
        Ok(WikiReport {
            declared: declaration.is_some(),
            notes_checked,
            findings,
        })
    }

    /// The unresolved and ambiguous link rules. It returns what the orphan
    /// rule and the parent page rule need, so the caller decides on them.
    /// With `wiki_mode`, a link from an `index` or `log` note does not count
    /// as a backlink: Kimün writes the index, and it lists every page.
    async fn check_links(
        &self,
        note: &NoteDetails,
        wiki_mode: bool,
        findings: &mut Vec<WikiFinding>,
    ) -> Result<NoteLinks, VaultError> {
        let path = &note.path;
        let linked_from_another = self.get_backlinks(path).await?.iter().any(|(entry, _)| {
            !entry.path.is_like(path) && !(wiki_mode && is_reserved_note(&entry.path))
        });
        let mut targets = Vec::new();
        let (_, links) = note.get_markdown_and_links();
        let mut seen = HashSet::new();
        for link in links {
            let LinkType::Note(target) = link.ltype else {
                continue;
            };
            if !seen.insert(link.raw_link.clone()) {
                continue;
            }
            let raw = &link.raw_link;
            match self.resolve_note_target(&target).await? {
                LinkResolution::Note(entry, _) => targets.push(entry.path),
                LinkResolution::Missing(_) => findings.push(finding(
                    WikiRule::UnresolvedLink,
                    path,
                    format!("The link \"{raw}\" points to no note."),
                )),
                LinkResolution::Ambiguous(hits) => findings.push(finding(
                    WikiRule::AmbiguousLink,
                    path,
                    format!("The link \"{raw}\" matches {} notes.", hits.len()),
                )),
            }
        }
        Ok(NoteLinks {
            linked_from_another,
            targets,
        })
    }

    /// The page rules: required properties, `type`, `generated`, `sources`,
    /// stale page, the description length and the group page description.
    async fn check_page(
        &self,
        d: &WikiDeclaration,
        page: &NoteDetails,
        kind: PageKind,
        findings: &mut Vec<WikiFinding>,
    ) -> Result<(), VaultError> {
        let path = &page.path;
        if let Some(message) = NoteProperties::yaml_parse_problem(
            &page.raw_text,
            "The frontmatter does not parse, so no property can be read.",
        ) {
            // No property can be read from a block that does not parse.
            // One clear finding beats a "has no property" finding for each
            // required name, which would send the author looking for a
            // property that is there.
            findings.push(finding(WikiRule::MissingProperty, path, message));
            return Ok(());
        }
        let props = NoteProperties::new(&page.raw_text, FrontmatterFormat::Yaml);
        if kind == PageKind::Group && !props.has_key(PROP_DESCRIPTION) {
            findings.push(finding(
                WikiRule::MissingGroupPage,
                path,
                "The group page has no \"description\" property.".to_string(),
            ));
        }
        if let Some(YamlNode::Scalar(description)) = props.node(PROP_DESCRIPTION) {
            let length = description.chars().count();
            if length > CATALOGUE_DESCRIPTION_CHARS {
                findings.push(finding(
                    WikiRule::LongDescription,
                    path,
                    format!(
                        "The description has {length} characters, and the catalogue shows {CATALOGUE_DESCRIPTION_CHARS}."
                    ),
                ));
            }
        }
        check_type(&props, path, findings);
        for name in &d.required_properties {
            // `type` has its own rule above. A group page and a parent page
            // have no sources. The missing description of a group page has
            // its own rule above.
            let is = |key| property_keys_match(name, key);
            let needed = !is(PROP_TYPE)
                && match kind {
                    PageKind::Plain => true,
                    PageKind::Parent => !is(PROP_SOURCES),
                    PageKind::Group => !is(PROP_SOURCES) && !is(PROP_DESCRIPTION),
                };
            if needed && !props.has_key(name) {
                findings.push(finding(
                    WikiRule::MissingProperty,
                    path,
                    format!("The page has no \"{name}\" property."),
                ));
            }
        }
        let at = check_generated(&props, path, findings);
        self.check_sources(&props, path, at, findings).await
    }

    /// The `sources` rules of one page: the list shape, a `resource` in each
    /// entry, a note at each resolved path, and stale page against `at`, the
    /// page's `generated.at`. An entry with a URI scheme is skipped.
    async fn check_sources(
        &self,
        props: &NoteProperties<'_>,
        path: &VaultPath,
        at: Option<GeneratedAt>,
        findings: &mut Vec<WikiFinding>,
    ) -> Result<(), VaultError> {
        if !props.has_key(PROP_SOURCES) {
            return Ok(());
        }
        let Some(Ok(sources)) = props.node(PROP_SOURCES).map(|n| read_sources(&n)) else {
            findings.push(finding(
                WikiRule::MissingSource,
                path,
                "The sources property must be a list of entries with a resource.".to_string(),
            ));
            return Ok(());
        };
        let mut checked: Vec<VaultPath> = Vec::new();
        for (number, source) in sources.iter().enumerate() {
            let Some(resource) = &source.resource else {
                findings.push(finding(
                    WikiRule::MissingSource,
                    path,
                    format!(
                        "Entry {} of sources has no resource. Write each entry as a map with a resource path.",
                        number + 1
                    ),
                ));
                continue;
            };
            if has_uri_scheme(resource) {
                continue;
            }
            let Some(target) = resolve_resource(path, resource) else {
                continue;
            };
            if checked.iter().any(|c| c.is_like(&target)) {
                continue;
            }
            checked.push(target.clone());
            if !self.exists(&target).await {
                findings.push(finding(
                    WikiRule::MissingSource,
                    path,
                    format!("The source \"{resource}\" names no note."),
                ));
                continue;
            }
            let Some(at) = &at else {
                continue;
            };
            if !target.is_note() {
                continue;
            }
            let source_properties = self.get_properties(&target).await?;
            if let Some(ingested) = value_of(&source_properties, INGESTED_AT) {
                if is_stale(at, ingested, &chrono::Local) {
                    findings.push(finding(
                        WikiRule::StalePage,
                        path,
                        format!(
                            "The source {target} was ingested after the page was last generated."
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    /// The source rules: source modified and unstamped.
    async fn check_source(
        &self,
        path: &VaultPath,
        findings: &mut Vec<WikiFinding>,
    ) -> Result<(), VaultError> {
        let text = self.get_note_text(path).await?;
        if !NoteProperties::new(&text, FrontmatterFormat::Yaml).parses() {
            findings.push(finding(
                WikiRule::SourceModified,
                path,
                "The source frontmatter does not parse, so its content_hash cannot be read."
                    .to_string(),
            ));
            return Ok(());
        }
        let properties = NoteDetails::properties_of(&text);
        match value_of(&properties, CONTENT_HASH) {
            Some(PropertyValue::Text(hash)) => {
                if *hash != body_hash(&text) {
                    findings.push(finding(
                        WikiRule::SourceModified,
                        path,
                        "The source text no longer matches its content_hash.".to_string(),
                    ));
                }
            }
            _ => findings.push(finding(
                WikiRule::Unstamped,
                path,
                "The source has no content_hash, so a change to it cannot be found.".to_string(),
            )),
        }
        Ok(())
    }

    /// The notes under the wiki folder, sorted by path, without the declared
    /// log and schema notes, the sources subtree and every `index` or `log`
    /// note. A missing wiki folder gives an empty list.
    pub(crate) async fn wiki_pages(
        &self,
        d: &WikiDeclaration,
    ) -> Result<Vec<VaultPath>, VaultError> {
        let mut pages = self.notes_under(&d.wiki_path()).await?;
        pages.retain(|p| is_wiki_page_of(d, p));
        Ok(pages)
    }

    /// The wiki pages whose text holds the file name of one of `sources`,
    /// in any case, as written or after its `%XX` sequences are decoded the
    /// way a `resource` is. These are the pages that may cite one of them.
    /// It is a cheap filter before the frontmatter is parsed, so a page in
    /// the list may still cite none. A page that cannot be read is left out,
    /// and a page under `skip` is left out without being read.
    pub(crate) async fn pages_naming_sources(
        &self,
        d: &WikiDeclaration,
        sources: &[VaultPath],
        skip: Option<&VaultPath>,
    ) -> Result<Vec<VaultPath>, VaultError> {
        let mut names: Vec<String> = sources
            .iter()
            .map(|source| source.get_name().to_lowercase())
            .collect();
        names.sort();
        names.dedup();
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let mut pages = Vec::new();
        for page in self.wiki_pages(d).await? {
            if skip.is_some_and(|folder| folder.is_ancestor_of(&page)) {
                continue;
            }
            let Ok(text) = nfs::load_note(self.workspace_path(), &page).await else {
                continue;
            };
            let plain = text.to_lowercase();
            // Decoded line by line: one `%XX` that is not UTF-8 makes the
            // decode give the raw text, and must not hide the other lines.
            let decoded: String = text
                .lines()
                .map(|line| percent_decode(line).to_lowercase())
                .collect::<Vec<_>>()
                .join("\n");
            let names_one =
                |name: &String| plain.contains(name.as_str()) || decoded.contains(name.as_str());
            if names.iter().any(names_one) {
                pages.push(page);
            }
        }
        Ok(pages)
    }

    /// The valid declaration a rename reads once, before it moves
    /// anything. `None` when the vault has no declaration or its file does
    /// not parse or breaks a rule: such a rename goes on as before.
    pub(crate) async fn declaration_for_rename(&self) -> Option<WikiDeclaration> {
        self.wiki_declaration().await.ok().flatten()
    }

    /// Writes `moved`, the declaration a rename made, after the move on
    /// disk. A failed write is logged and gives an empty outcome: the
    /// rename has happened, and `wiki check` shows the result.
    pub(crate) async fn write_moved_declaration(
        &self,
        moved: Option<MovedDeclaration>,
    ) -> RenameOutcome {
        let Some((declaration, changes)) = moved else {
            return RenameOutcome::default();
        };
        match wiki_declaration::write_wiki_declaration(self.workspace_path(), &declaration).await {
            Ok(()) => RenameOutcome {
                declaration_changes: changes,
            },
            Err(e) => {
                log::warn!("wiki: could not update {DECLARATION_LABEL} after a move: {e}");
                RenameOutcome::default()
            }
        }
    }

    /// The notes whose `sources` entries a move of the folder `from` to `to`
    /// may change, each as its path before and after the move. These are
    /// every note under `from`, and, when the folder can hold sources, the
    /// wiki pages outside it that name one of the moved sources (notes and
    /// attachments). Empty
    /// when the vault has no valid declaration (`declaration` is `None`).
    /// Never an error: a failed scan is logged and gives what it found, so
    /// the move goes on.
    pub(crate) async fn folder_source_candidates(
        &self,
        declaration: Option<&WikiDeclaration>,
        from: &VaultPath,
        to: &VaultPath,
    ) -> Vec<(VaultPath, VaultPath)> {
        let Some(d) = declaration else {
            return Vec::new();
        };
        let (from, to) = (from.flatten().absolute(), to.flatten().absolute());
        // Attachments too: a page may cite a PDF or an image.
        let files = self.files_under(&from).await.unwrap_or_else(|e| {
            log::warn!("wiki: could not list the files of a moved folder: {e}");
            Vec::new()
        });
        let mut notes: Vec<(VaultPath, VaultPath)> = files
            .iter()
            .filter(|file| file.is_note())
            .filter_map(|note| moved_by_folder(note, &from, &to).map(|n| (note.clone(), n)))
            .collect();
        let sources = d.sources_path().flatten().absolute();
        let holds_sources = sources.is_like(&from)
            || from.is_ancestor_of(&sources)
            || sources.is_ancestor_of(&from);
        if !holds_sources {
            return notes;
        }
        let moved: Vec<VaultPath> = files
            .into_iter()
            .filter(|file| sources.is_ancestor_of(file))
            .collect();
        // The pages under `from` are in `notes` already, so the scan
        // skips them without reading them.
        match self.pages_naming_sources(d, &moved, Some(&from)).await {
            Ok(pages) => notes.extend(pages.into_iter().map(|page| (page.clone(), page))),
            Err(e) => log::warn!("wiki: could not scan the pages that cite moved sources: {e}"),
        }
        notes
    }

    /// The new text of each of `notes` (paths before and after a move of
    /// the folder `from` to `to`) whose `sources` entries change, as the
    /// path before, the path after and the text. A note that cannot be
    /// read, has nothing to change, or whose frontmatter refuses the edit is
    /// left out.
    pub(crate) async fn folder_source_rewrites(
        &self,
        from: &VaultPath,
        to: &VaultPath,
        notes: &[(VaultPath, VaultPath)],
    ) -> Vec<(VaultPath, VaultPath, String)> {
        let (from, to) = (from.flatten().absolute(), to.flatten().absolute());
        let moved = |target: &VaultPath| moved_by_folder(target, &from, &to);
        let mut out = Vec::new();
        for (old, new) in notes {
            let Ok(text) = nfs::load_note(self.workspace_path(), old).await else {
                continue;
            };
            if let Some(updated) =
                crate::wiki_okf::retarget_sources(&nfs::to_lf(&text), old, new, moved)
            {
                out.push((old.clone(), new.clone(), updated));
            }
        }
        out
    }

    /// The wiki pages a rename of the note `from` may have to rewrite, so
    /// that their `sources` entries follow it. `None` when the rename moves
    /// no source: the vault has no valid declaration (`declaration` is
    /// `None`), or `from` lies outside the sources folder. Never an error: a
    /// failed scan gives an empty list and the rename goes on.
    pub(crate) async fn source_citing_pages(
        &self,
        declaration: Option<&WikiDeclaration>,
        from: &VaultPath,
    ) -> Option<Vec<VaultPath>> {
        let declaration = declaration?;
        let from = from.flatten().absolute();
        if !from.is_note() || !declaration.sources_path().is_ancestor_of(&from) {
            return None;
        }
        match self.pages_naming_sources(declaration, &[from], None).await {
            Ok(pages) => Some(pages),
            Err(e) => {
                log::warn!("wiki: could not scan the pages that cite a renamed source: {e}");
                Some(Vec::new())
            }
        }
    }

    /// Adds `source` to the `sources` list of `page`, as an entry with a
    /// `resource` relative to the page and an `id` from the source's file
    /// name. A taken `id` gets `-2`, `-3` and so on. An entry that already
    /// names the source leaves the page unwritten. It refuses a source
    /// outside the sources folder and a page that is not a wiki page. It
    /// writes as an automated edit, with a backup. Without a declaration it
    /// gives `WikiNotDeclared`.
    pub async fn wiki_cite_source(
        &self,
        page: &VaultPath,
        source: &VaultPath,
    ) -> Result<(), VaultError> {
        self.cite_source(page, source).await.map(|_| ())
    }

    /// [`Self::wiki_cite_source`], giving whether it wrote the page.
    pub(crate) async fn cite_source(
        &self,
        page: &VaultPath,
        source: &VaultPath,
    ) -> Result<bool, VaultError> {
        let declaration = self
            .wiki_declaration()
            .await?
            .ok_or(VaultError::WikiNotDeclared)?;
        let (page, source) = (page.flatten().absolute(), source.flatten().absolute());
        if !source.is_note() || !declaration.sources_path().is_ancestor_of(&source) {
            return Err(VaultError::InvalidInput(format!(
                "{source} is not in the sources folder {}. A page can only cite a note from the sources folder.",
                declaration.sources_path()
            )));
        }
        if !is_wiki_page_of(&declaration, &page) {
            return Err(VaultError::InvalidInput(format!(
                "{page} is not a wiki page. Only a wiki page can cite a source."
            )));
        }
        let vault = self.automated();
        let _guard = vault.lock_note(&page).await;
        let text = nfs::to_lf(&vault.get_note_text(&page).await?);
        let properties = NoteProperties::new(&text, FrontmatterFormat::Yaml);
        // Existing items stay exactly as read: maps keep every key, and an
        // item that is not a map stays too. `wiki check` reports those.
        let mut items = match properties.node(PROP_SOURCES) {
            None | Some(YamlNode::Null) => Vec::new(),
            Some(YamlNode::List(items)) => items,
            Some(_) => {
                return Err(VaultError::InvalidProperty {
                    key: PROP_SOURCES.to_string(),
                    message: format!(
                        "{page} has a sources property that is not a list. It must be a list of entries with a resource."
                    ),
                })
            }
        };
        let entries = read_sources(&YamlNode::List(items.clone())).unwrap_or_default();
        let cited = entries.iter().any(|e| {
            e.resource
                .as_deref()
                .and_then(|r| resolve_resource(&page, r))
                .is_some_and(|target| target.is_like(&source))
        });
        if cited {
            return Ok(false);
        }
        let base = source_id(&source);
        let taken = |id: &str| entries.iter().any(|e| e.id.as_deref() == Some(id));
        let mut id = base.clone();
        let mut n = 2;
        while taken(&id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        items.push(YamlNode::Map(vec![
            (
                "resource".to_string(),
                YamlNode::Scalar(okf_link_path(&source, &page)),
            ),
            ("id".to_string(), YamlNode::Scalar(id)),
        ]));
        let updated = properties
            .set_node(PROP_SOURCES, &YamlNode::List(items))
            .map_err(|e| Self::frontmatter_error(&page, PROP_SOURCES, e))?;
        vault.save_note_unlocked(&page, updated).await?;
        Ok(true)
    }

    /// Adds `text` to the log note as the first bullet under today's
    /// heading; see `wiki_add_log_entry_on`.
    pub async fn wiki_add_log_entry(&self, text: &str) -> Result<(), VaultError> {
        self.wiki_add_log_entry_on(text, chrono::Local::now().date_naive())
            .await
    }

    /// Adds `text` to the declared log note as the first bullet under
    /// `## <today>`. A missing heading goes above the newest one. A missing
    /// log note is created from the template first. A line break in `text`
    /// becomes a space. It writes as an automated edit, with a backup.
    /// Empty text is refused. Without a declaration it gives
    /// `WikiNotDeclared`.
    pub(crate) async fn wiki_add_log_entry_on(
        &self,
        text: &str,
        today: chrono::NaiveDate,
    ) -> Result<(), VaultError> {
        if text.trim().is_empty() {
            return Err(VaultError::InvalidInput(
                "A log entry needs some text.".to_string(),
            ));
        }
        let declaration = self
            .wiki_declaration()
            .await?
            .ok_or(VaultError::WikiNotDeclared)?;
        let log = declaration.log_path();
        let vault = self.automated();
        let _guard = vault.lock_note(&log).await;
        let current = match vault.get_note_text(&log).await {
            Ok(current) => Some(nfs::to_lf(&current)),
            Err(e) if e.is_not_found() => None,
            Err(e) => return Err(e),
        };
        match current {
            Some(current) => {
                let updated = with_log_entry(&current, today, text);
                vault.save_note_unlocked(&log, updated).await?;
            }
            None => {
                let created = with_log_entry(&log_template(today), today, text);
                vault.create_note(&log, created).await?;
            }
        }
        Ok(())
    }

    /// Sets the `generated` map of `path` to `by` and `at`, keeping the text
    /// of every other key. A note with no frontmatter gets a YAML block. A
    /// TOML block cannot hold a map, so that note is left alone with a
    /// warning. The write goes through this vault, with its backup setting.
    pub(crate) async fn set_generated(
        &self,
        path: &VaultPath,
        by: &str,
        at: chrono::DateTime<chrono::Utc>,
    ) -> Result<(), VaultError> {
        let _guard = self.lock_note(path).await;
        let text = nfs::to_lf(&self.get_note_text(path).await?);
        let updated = match NoteProperties::new(&text, FrontmatterFormat::Yaml)
            .set_node(PROP_GENERATED, &generated_node(by, at))
        {
            Ok(updated) => updated,
            Err(FrontmatterError::Refused(reason)) => {
                log::warn!("Did not set generated on {path}: {reason}");
                return Ok(());
            }
            Err(e) => return Err(Self::frontmatter_error(path, PROP_GENERATED, e)),
        };
        if updated != text {
            self.save_note_unlocked(path, updated).await?;
        }
        Ok(())
    }

    /// Every note under `folder`, at any depth, sorted by path. A missing
    /// folder gives an empty list.
    pub(crate) async fn notes_under(
        &self,
        folder: &VaultPath,
    ) -> Result<Vec<VaultPath>, VaultError> {
        self.entries_under(folder, |t| matches!(t, ResultType::Note(_)))
            .await
    }

    /// Every note and attachment under `folder`, at any depth, sorted by
    /// path. A missing folder gives an empty list.
    pub(crate) async fn files_under(
        &self,
        folder: &VaultPath,
    ) -> Result<Vec<VaultPath>, VaultError> {
        self.entries_under(folder, |t| !matches!(t, ResultType::Directory))
            .await
    }

    /// The entries under `folder`, at any depth, whose type `keep` accepts,
    /// sorted by path. A missing folder gives an empty list.
    async fn entries_under(
        &self,
        folder: &VaultPath,
        keep: impl Fn(&ResultType) -> bool,
    ) -> Result<Vec<VaultPath>, VaultError> {
        if !self.exists(folder).await {
            return Ok(Vec::new());
        }
        let options = VaultBrowseOptionsBuilder::new(folder)
            .recursive(true)
            .build();
        let mut paths: Vec<VaultPath> = self
            .browse_vault(options)
            .await?
            .into_iter()
            .filter(|e| keep(&e.rtype))
            .map(|e| e.path)
            .collect();
        paths.sort();
        Ok(paths)
    }

    /// Stamps one note. A note whose frontmatter does not parse, or parses but
    /// refuses the property edit, is left alone. A read or write error is
    /// still an error.
    async fn stamp_note(
        &self,
        path: &VaultPath,
        today: chrono::NaiveDate,
    ) -> Result<Stamp, VaultError> {
        let _guard = self.lock_note(path).await;
        let text = nfs::to_lf(&self.get_note_text(path).await?);
        if !NoteProperties::new(&text, FrontmatterFormat::Yaml).parses() {
            return Ok(Stamp::BrokenFrontmatter);
        }
        let properties = NoteDetails::properties_of(text.clone());
        if value_of(&properties, CONTENT_HASH).is_some() {
            return Ok(Stamp::AlreadyStamped);
        }
        let hash = PropertyValue::Text(body_hash(&text));
        // Both edits happen in memory. A refusal returns before anything is
        // written, so the file stays as it was.
        let set = |text: &str, key: &str, value: &PropertyValue| {
            NoteProperties::new(text, FrontmatterFormat::Yaml).set(key, value)
        };
        let refused = |key: &str, e| match Self::frontmatter_error(path, key, e) {
            VaultError::InvalidProperty { .. } => Ok(Stamp::Uneditable(key.to_string())),
            other => Err(other),
        };
        let mut updated = match set(&text, CONTENT_HASH, &hash) {
            Ok(t) => t,
            Err(e) => return refused(CONTENT_HASH, e),
        };
        if value_of(&properties, INGESTED_AT).is_none() {
            updated = match set(&updated, INGESTED_AT, &PropertyValue::Date(today)) {
                Ok(t) => t,
                Err(e) => return refused(INGESTED_AT, e),
            };
        }
        self.save_note_unchecked(path, updated).await?;
        Ok(Stamp::Written)
    }
}

/// What the page rules of [`NoteVault::wiki_check`] see in a wiki page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PageKind {
    /// An ordinary page.
    Plain,
    /// The group page of a subfolder, `<wiki>/<f>/<f>`.
    Group,
    /// A page at the top of the wiki folder that links a group page, such
    /// as the old group page of a split.
    Parent,
}

/// What [`NoteVault::check_links`] found in one note.
struct NoteLinks {
    /// Whether another note links to it.
    linked_from_another: bool,
    /// The notes its links lead to. Ambiguous and missing links are left out.
    targets: Vec<VaultPath>,
}

/// Whether `page` is a parent page: it lies directly in `wiki`, and one of
/// `targets`, the notes it links to, is a group page.
fn is_parent_page(wiki: &VaultPath, page: &VaultPath, targets: &[VaultPath]) -> bool {
    page.get_parent_path().0.is_like(wiki) && targets.iter().any(|t| is_group_page(wiki, t))
}

fn orphan(path: &VaultPath) -> WikiFinding {
    finding(
        WikiRule::Orphan,
        path,
        "No other note links to this note.".to_string(),
    )
}

/// What [`NoteVault::stamp_note`] did with one note.
enum Stamp {
    Written,
    AlreadyStamped,
    BrokenFrontmatter,
    /// The frontmatter parses but refused an edit of this property.
    Uneditable(String),
}

fn finding(rule: WikiRule, path: &VaultPath, message: String) -> WikiFinding {
    WikiFinding {
        rule,
        severity: rule.severity(),
        path: path.clone(),
        message,
    }
}

/// The value of property `key`, matched case-insensitively. A key with no
/// value counts as absent.
pub(crate) fn value_of<'a>(
    properties: &'a [PropertyEntry],
    key: &str,
) -> Option<&'a PropertyValue> {
    properties
        .iter()
        .find(|(k, _)| crate::note::property_keys_match(k, key))
        .and_then(|(_, v)| v.as_ref())
}

/// Whether `path` is a page of the wiki that `d` declares: a note under the
/// wiki folder that is not the declared log or schema note, not under the
/// sources folder, and not an `index` or `log` note. It reads the
/// declaration, not the index, so it also holds for a wiki declared after
/// the vault was opened.
pub(crate) fn is_wiki_page_of(d: &WikiDeclaration, path: &VaultPath) -> bool {
    let path = path.flatten().absolute();
    path.is_note()
        && d.wiki_path().is_ancestor_of(&path)
        && !path.is_like(&d.log_path())
        && !path.is_like(&d.schema_path())
        && !d.sources_path().is_ancestor_of(&path)
        && !is_reserved_note(&path)
}

fn invalid(detail: String) -> VaultError {
    VaultError::InvalidWikiDeclaration {
        message: format!("Invalid .kimun/wiki.toml: {detail}"),
    }
}

/// The text value of property `key`, cut to the catalogue description length.
fn text_property(properties: &[PropertyEntry], key: &str) -> Option<String> {
    match value_of(properties, key) {
        Some(PropertyValue::Text(t)) => Some(cut_text(t, CATALOGUE_DESCRIPTION_CHARS)),
        _ => None,
    }
}

/// `text`, or its first characters and `...` when it has more than `max`
/// characters, so the result has at most `max`. The cut is on a character
/// boundary.
pub(crate) fn cut_text(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max.saturating_sub(3)).collect();
    format!("{kept}...")
}

/// The direct child folder of `wiki` that holds `page`, or `wiki` for a page
/// at the top.
pub(crate) fn group_folder_of(wiki: &VaultPath, page: &VaultPath) -> VaultPath {
    let depth = wiki.get_slices().len();
    let slices = page.get_slices();
    if slices.len() > depth + 1 {
        wiki.append(&VaultPath::new(&slices[depth]))
    } else {
        wiki.clone()
    }
}

/// Whether `page` is the group page of a direct child folder `f` of `wiki`,
/// that is `<wiki>/<f>/<f>`.
pub(crate) fn is_group_page(wiki: &VaultPath, page: &VaultPath) -> bool {
    let folder = group_folder_of(wiki, page);
    !folder.is_like(wiki) && page.is_like(&crate::wiki::group_page_path(&folder))
}

/// The `type` rule: every page needs a non-empty `type`, whatever the
/// declaration lists (design decision 34).
fn check_type(props: &NoteProperties<'_>, path: &VaultPath, findings: &mut Vec<WikiFinding>) {
    let message = match props.node(PROP_TYPE) {
        None => {
            findings.push(finding(
                WikiRule::MissingProperty,
                path,
                format!("The page has no \"{PROP_TYPE}\" property."),
            ));
            return;
        }
        Some(YamlNode::Scalar(text)) if !text.trim().is_empty() => return,
        Some(YamlNode::Scalar(_) | YamlNode::Null) => {
            "The \"type\" property is empty. Write what kind of page it is, such as Concept."
        }
        Some(_) => "The \"type\" property must be text, such as Concept.",
    };
    findings.push(finding(
        WikiRule::InvalidProperty,
        path,
        message.to_string(),
    ));
}

/// The `generated` rule: when the page has it, it is a map with a non-empty
/// `by` and an `at` that parses. Each failure is one finding. It returns
/// `at` when it parses, for the stale page rule.
fn check_generated(
    props: &NoteProperties<'_>,
    path: &VaultPath,
    findings: &mut Vec<WikiFinding>,
) -> Option<GeneratedAt> {
    if !props.has_key(PROP_GENERATED) {
        return None;
    }
    let mut invalid = |message: String| {
        findings.push(finding(WikiRule::InvalidProperty, path, message));
    };
    let generated = match read_generated(&props.node(PROP_GENERATED)?) {
        Ok(generated) => generated,
        Err(message) => {
            invalid(message);
            return None;
        }
    };
    if generated.by.is_none() {
        invalid(
            "generated has no by value, or an empty one (generated.by). Write who made the page, such as claude-code/opus-5.5."
                .to_string(),
        );
    }
    if generated.at.is_none() {
        invalid(match &generated.at_text {
            Some(text) => format!(
                "generated.at \"{text}\" is not a date or a time with an offset, such as {AT_EXAMPLE}."
            ),
            None => format!(
                "generated.at is empty. Write a date or a time with an offset, such as {AT_EXAMPLE}."
            ),
        });
    }
    generated.at
}

/// The example `generated.at` value in the finding messages.
const AT_EXAMPLE: &str = "2026-12-03T10:00:00Z";

/// The wikilink rule: one finding for each distinct `[[...]]` target in the
/// body of a wiki page.
fn check_wikilinks(page: &NoteDetails, findings: &mut Vec<WikiFinding>) {
    let mut seen = HashSet::new();
    for target in wikilink_targets(&page.raw_text) {
        if seen.insert(target.clone()) {
            findings.push(finding(
                WikiRule::WikilinkInWiki,
                &page.path,
                format!(
                    "The link \"[[{target}]]\" is a wikilink. Other OKF tools cannot follow it. Write it as a Markdown link with a relative path."
                ),
            ));
        }
    }
}

/// The declaration rules: the sources folder sits inside the wiki folder,
/// and the log note is named `log`.
fn check_declaration(d: &WikiDeclaration, findings: &mut Vec<WikiFinding>) {
    let (wiki, sources, log) = (d.wiki_path(), d.sources_path(), d.log_path());
    if !wiki.is_ancestor_of(&sources) {
        findings.push(finding(
            WikiRule::SourcesOutsideWiki,
            &sources,
            format!(
                "The sources folder is outside the wiki folder {wiki}, so a copy of the wiki folder does not hold its sources. Move the sources folder into {wiki} in Kimün, and Kimün updates {DECLARATION_LABEL}. If you move the files outside Kimün, change \"sources\" in {DECLARATION_LABEL} by hand."
            ),
        ));
    }
    if !log.get_clean_name().eq_ignore_ascii_case(LOG_NOTE) {
        findings.push(finding(
            WikiRule::LogName,
            &log,
            format!(
                "OKF reserves the name log.md for the log. Rename the log note to log.md in Kimün, and Kimün updates {DECLARATION_LABEL}. If you rename the file outside Kimün, change \"log\" in {DECLARATION_LABEL} by hand."
            ),
        ));
    }
}

/// Where `path` lands when the folder `from` moves to `to`: the same place
/// below `to`. `None` when `path` is not `from` or below it.
fn moved_by_folder(path: &VaultPath, from: &VaultPath, to: &VaultPath) -> Option<VaultPath> {
    let path = path.flatten().absolute();
    if path.is_like(from) {
        return Some(to.clone());
    }
    from.is_ancestor_of(&path)
        .then(|| to.append(&path.get_relative_to(from)).flatten().absolute())
}

/// A declaration after a move, and the keys the move changed with their
/// new paths, in the order sources, wiki, log, schema.
pub(crate) type MovedDeclaration = (WikiDeclaration, Vec<DeclarationChange>);

/// `declaration` after a move of `from` to `to`, a folder or a note. A
/// declared path that is `from` or lies below it moves with it, and its
/// new text is the flat absolute form `wiki init` writes. The other paths
/// keep their text. `None` when the move changes no declared path.
pub(crate) fn declaration_after_move(
    declaration: &WikiDeclaration,
    from: &VaultPath,
    to: &VaultPath,
) -> Option<MovedDeclaration> {
    let (from, to) = (from.flatten().absolute(), to.flatten().absolute());
    let mut moved = declaration.clone();
    let mut changes = Vec::new();
    let fields = [
        (
            WikiDeclarationKey::Sources,
            declaration.sources_path(),
            &mut moved.sources,
        ),
        (
            WikiDeclarationKey::Wiki,
            declaration.wiki_path(),
            &mut moved.wiki,
        ),
        (
            WikiDeclarationKey::Log,
            declaration.log_path(),
            &mut moved.log,
        ),
        (
            WikiDeclarationKey::Schema,
            declaration.schema_path(),
            &mut moved.schema,
        ),
    ];
    for (key, path, text) in fields {
        let new = moved_by_folder(&path, &from, &to).filter(|new| !new.is_like(&path));
        if let Some(new) = new {
            *text = new.to_string();
            changes.push(DeclarationChange { key, path: new });
        }
    }
    (!changes.is_empty()).then_some((moved, changes))
}

/// [`declaration_after_move`] on the declaration a rename read, checked
/// with [`WikiDeclaration::validate`]. A move that would break the
/// declaration is refused before anything changes on disk.
pub(crate) fn checked_declaration_move(
    declaration: Option<&WikiDeclaration>,
    from: &VaultPath,
    to: &VaultPath,
) -> Result<Option<MovedDeclaration>, VaultError> {
    let Some(moved) = declaration.and_then(|d| declaration_after_move(d, from, to)) else {
        return Ok(None);
    };
    moved.0.validate().map_err(|detail| {
        VaultError::InvalidInput(format!(
            "This move would break {DECLARATION_LABEL}: {detail}. Nothing was moved."
        ))
    })?;
    Ok(Some(moved))
}
