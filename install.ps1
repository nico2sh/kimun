# Kimün installer for Windows: downloads the latest stable release, verifies its
# checksum, installs the apps into a user-writable folder, and records an install
# marker so the app knows how it may update itself.
#
#   irm https://kimun.2co.dev/install.ps1 | iex                                           # both apps
#   & ([scriptblock]::Create((irm https://kimun.2co.dev/install.ps1))) -Tui                # the terminal app only
#   & ([scriptblock]::Create((irm https://kimun.2co.dev/install.ps1))) -Gui                # the desktop app only
#   $env:KIMUN_GUI = 1; irm https://kimun.2co.dev/install.ps1 | iex                        # the same, in one line
#
# With no option (or with both -Tui and -Gui) the script installs the desktop app with the
# terminal app that comes with it, both from the desktop package, into one folder. The
# terminal app is then owned by the desktop app: it updates when the desktop app updates
# (the "desktop" channel). If the desktop package cannot be installed, the script fails:
# run it with -Tui for the terminal app alone. If another kimun comes first on your PATH,
# the script says so and leaves it alone. No admin needed. Running it again updates the
# apps (an open one keeps running until it quits). If you installed the terminal app alone
# with -Tui, pass -Tui again: a run with no option also installs the desktop app, and kimun
# then moves to the "desktop" channel.
#
# Options:
#   -Tui                install only the standalone terminal app (kimun). It updates itself
#                       (the "script" channel)
#   -Gui                install only the desktop app (kimun-gui), with no kimun command
#   -Uninstall          remove what this script installed: both apps, or only the one that
#                       -Tui or -Gui names. With -Gui, a terminal app that comes with the
#                       desktop app goes too. Your notes and configuration are not touched
#
# Env overrides:
#   KIMUN_TUI=1         the same as -Tui, for the `irm | iex` form
#   KIMUN_GUI=1         the same as -Gui, for the `irm | iex` form
#   KIMUN_UNINSTALL=1   the same as -Uninstall, for the `irm | iex` form
#   KIMUN_INSTALL_DIR   install location (default: %LOCALAPPDATA%\Programs\kimun)
#   KIMUN_VERSION       install this version instead of the latest stable release
#                       (a pre-release too, e.g. 0.25.0-beta.1)
#   KIMUN_DOWNLOAD_BASE where the release's files are fetched from (default: the
#                       release's GitHub download URL); for testing
#   KIMUN_MANIFEST_URL  the release manifest (default: https://kimun.2co.dev/latest.json);
#                       for testing
#   KIMUN_RELEASES_API  the GitHub releases list used when the manifest cannot be read
#                       (default: the repository's api.github.com URL); for testing
#   KIMUN_TEST_FAIL_MOVE  an app name (kimun or kimun-gui) whose new exe fails to move into
#                       place, to test that the old one comes back; for testing
#
# The desktop app also gets a Start-menu shortcut. The folder is added to your
# user PATH, so `kimun` and `kimun-gui` work in a new terminal.

param([switch]$Tui, [switch]$Gui, [switch]$Uninstall)

# Its own scope: under `irm | iex` it would otherwise set the caller's variables.
# The try/finally clears the switches even when the script block throws: a left-over
# KIMUN_UNINSTALL=1 would make the caller's next install run the uninstaller.
try {
& {
param([bool]$WantTui, [bool]$WantGui, [bool]$WantUninstall)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

# throw, not exit: under `irm | iex`, exit would close the person's window.
function Fail($why) { throw "kimun: $why" }

# Releases carry checksums-sha256.txt.minisig, a minisign signature of their checksums file
# (.github/RELEASING.md, "Signing"). $signingPubKey is release-signing.pub, line 2; empty means
# signing is not live yet and nothing is checked. With a key and minisign installed the signature
# is checked and the digest comes from the file it signed. A missing signature is an error for the
# latest release (what the unsigned manifest names) and a warning for a version pinned with
# KIMUN_VERSION, which may predate signing. Without minisign the install goes on on the sha256
# alone, and says so.
$signingPubKey = "RWS64g2Q9vGQfwr3tC6fK3UgWdkKkLfz5KLmcTZhewdMmCHHkkfIgNf8"

$repo = "nico2sh/kimun"
$tagPrefix = "kimun-notes-v"
$tuiRetry = '& ([scriptblock]::Create((irm https://kimun.2co.dev/install.ps1))) -Tui'
# What the functions below report back (a hashtable: they change it, not a copy of it).
$state = @{ Removed = $false; Dir = ""; MarkerDir = "" }

$dir = if ($env:KIMUN_INSTALL_DIR) { $env:KIMUN_INSTALL_DIR.TrimEnd("\", "/") } else { Join-Path $env:LOCALAPPDATA "Programs\kimun" }
# Must match the app: %USERPROFILE%\kimun (see kimun_core::system::app_dir).
$configDir = Join-Path $env:USERPROFILE "kimun"
$marker = Join-Path $configDir "install.toml"

# No option, or both: the desktop package with the terminal app that comes with it. -Tui or
# -Gui alone: that app only. (An uninstall with no option removes both.)
if ($WantTui -eq $WantGui) { $WantTui = $true; $WantGui = $true }

# What the marker records: the folder of the install it belongs to, and the channel. The
# installer writes the folder as a TOML literal string (single quotes); a hand-edited
# double-quoted one is read too. Empty strings when there is no marker.
function Read-Marker {
    $markerDir = ""; $channel = ""
    if (Test-Path $marker) {
        # UTF-8, as the installers and the app write it: Windows PowerShell 5.1 reads ANSI otherwise.
        foreach ($l in Get-Content -Encoding UTF8 $marker) {
            if (-not $markerDir -and $l -match "^install_dir = '(.*)'\s*$") { $markerDir = $Matches[1] }
            elseif (-not $markerDir -and $l -match '^install_dir = "(.*)"\s*$') { $markerDir = $Matches[1].Replace('\\', '\').Replace('\"', '"') }
            elseif (-not $channel -and $l -match '^channel = "(.*)"\s*$') { $channel = $Matches[1] }
        }
        $markerDir = $markerDir.TrimEnd("\", "/")
    }
    return @{ Dir = $markerDir; Channel = $channel }
}

# Resolve the folder to remove from, once, before the first app goes: removing the terminal
# app can remove the marker, and the desktop app's pass must see the same folder.
function Resolve-UninstallDir {
    $markerDir = (Read-Marker).Dir
    $resolved = $dir
    if (-not $env:KIMUN_INSTALL_DIR) {
        if ($markerDir) { $resolved = $markerDir }
        elseif (Test-Path $marker) { Write-Warning "could not read install_dir from $marker : using $dir" }
    }
    $state.Dir = $resolved
    $state.MarkerDir = $markerDir
}

function Uninstall-App($bin) {
    # Remove what the installer put in place for $bin: the app's exe, for the desktop app its
    # Start-menu shortcut, and, once neither app is left, the marker, the PATH entry and
    # the folder (only if empty). Notes and configuration are not touched. The folder is
    # the one the marker records, unless KIMUN_INSTALL_DIR says otherwise.
    $dir = $state.Dir
    $markerDir = $state.MarkerDir
    # A running app's exe cannot be deleted but can be renamed: it goes to .old and the
    # next install or uninstall removes it.
    $exe = Join-Path $dir "$bin.exe"
    foreach ($f in @("$exe.old", $exe)) {
        if (Test-Path $f) {
            try { Remove-Item -Force $f; Write-Host "Removed $f"; $state.Removed = $true }
            catch {
                if ($f -eq $exe) {
                    # The exe stays when this fails too, so the marker and PATH entry stay for the re-run.
                    try {
                        Move-Item -Force $exe "$exe.old"
                        Write-Warning "$bin is running: close it, then run the uninstall again to remove $exe.old"
                        $state.Removed = $true
                    } catch {
                        Write-Warning "$bin is running and could not be renamed: close it, then run the uninstall again"
                    }
                } else {
                    Write-Warning "could not remove $f : close the app, then run the uninstall again"
                }
            }
        }
    }
    if ($bin -eq "kimun-gui") {
        $programs = [Environment]::GetFolderPath("Programs")
        if (-not $programs) { $programs = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs" }
        $menu = Join-Path $programs "Kim$([char]0xFC)n.lnk"
        if (Test-Path $menu) { Remove-Item -Force $menu; Write-Host "Removed $menu"; $state.Removed = $true }
    }
    # A leftover .old file is an app that is still there: the second run needs the marker and
    # the PATH entry to find it.
    $left = $false
    foreach ($n in @("kimun.exe", "kimun-gui.exe", "kimun.exe.old", "kimun-gui.exe.old")) {
        if (Test-Path (Join-Path $dir $n)) { $left = $true }
    }
    if (-not $left) {
        # The marker goes only when it belongs to this folder (or names none we could read).
        if ((Test-Path $marker) -and (-not $markerDir -or $markerDir -ieq $dir.TrimEnd("\", "/"))) {
            Remove-Item -Force $marker; Write-Host "Removed $marker"; $state.Removed = $true
        }
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Environment", $true)
        try {
            $raw = [string]$key.GetValue("Path", "", [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            $parts = @($raw -split ";" | Where-Object { $_ -ne "" })
            # An entry matches as written or once its %VARIABLES% are expanded.
            $target = $dir.TrimEnd("\")
            $kept = @($parts | Where-Object {
                $entry = $_.Trim().TrimEnd("\")
                ($entry -ine $target) -and ([Environment]::ExpandEnvironmentVariables($entry).TrimEnd("\") -ine $target)
            })
            if ($kept.Count -ne $parts.Count) {
                $kind = $key.GetValueKind("Path")
                $key.SetValue("Path", ($kept -join ";"), $kind)
                [Environment]::SetEnvironmentVariable("KIMUN_INSTALLING", "1", "User")
                [Environment]::SetEnvironmentVariable("KIMUN_INSTALLING", $null, "User")
                Write-Host "Removed $dir from your PATH"
                $state.Removed = $true
            }
        } finally {
            $key.Close()
        }
        if ((Test-Path $dir) -and -not (Get-ChildItem -Force $dir)) { Remove-Item -Force $dir; Write-Host "Removed $dir" }
    }
}

if ($WantUninstall) {
    Resolve-UninstallDir
    # The terminal app that comes with the desktop app goes with it.
    if ($WantGui -and -not $WantTui -and (Read-Marker).Channel -eq "desktop" -and $state.MarkerDir -ieq $state.Dir.TrimEnd("\", "/")) {
        $WantTui = $true
    }
    if ($WantTui) { Uninstall-App "kimun" }
    if ($WantGui) { Uninstall-App "kimun-gui" }
    if ($state.Removed) { Write-Host "Done. Your notes and configuration in $configDir were not touched." }
    else { Write-Host "Nothing to remove: no app found in $($state.Dir)." }
    return
}

$arch = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
if ($arch -ne "AMD64") { Fail "no build for $arch Windows yet (x64 only)" }
$platform = "windows-x64"

# Windows' own tar: Git Bash's, often first on PATH, takes C:\ for a remote host.
$tar = Join-Path $env:SystemRoot "System32\tar.exe"
if (-not (Get-Command curl.exe -ErrorAction SilentlyContinue) -or -not (Test-Path $tar)) {
    Fail "needs curl.exe and tar.exe (Windows 10 1803 or newer)"
}

$tmp = Join-Path ([IO.Path]::GetTempPath()) "kimun-install-$PID"
New-Item -ItemType Directory -Force $tmp | Out-Null
try {
    # The latest *stable* app release: from the manifest (latest.json, see
    # .github/scripts/release_manifest.py), else from the GitHub API. The API's
    # /releases/latest cannot be used: this repo publishes several tag series
    # (kimun-notes-v* for the app, kimun_core-v*, and the old kimun_server-v*), and "latest" is the
    # newest of any. So that list (newest first, and only the newest 100 across all
    # series) is scanned for the first app tag with no pre-release suffix (a hyphen).
    $manifestUrl = if ($env:KIMUN_MANIFEST_URL) { $env:KIMUN_MANIFEST_URL } else { "https://kimun.2co.dev/latest.json" }
    $releasesApi = if ($env:KIMUN_RELEASES_API) { $env:KIMUN_RELEASES_API } else { "https://api.github.com/repos/$repo/releases?per_page=100" }
    $app = $null   # the manifest's "app" section, when it was used
    $version = $env:KIMUN_VERSION
    if ($version) {
        Write-Host "Version (pinned): $version"
    } else {
        Write-Host "Resolving latest release..."
        # Anything unexpected about the manifest is not an error: say why and use the API.
        $why = $null
        curl.exe -fsL $manifestUrl -o "$tmp\latest.json"
        if ($LASTEXITCODE) {
            $why = "cannot reach $manifestUrl"
        } else {
            try { $m = Get-Content -Raw "$tmp\latest.json" | ConvertFrom-Json } catch { $m = $null }
            if (-not $m -or $m.schema -ne 1) { $why = "$manifestUrl is in a format this installer does not know" }
            elseif (-not $m.app -or $m.app.version -notmatch '^[0-9A-Za-z.+-]+$') { $why = "$manifestUrl names no app release" }
            else { $app = $m.app; $version = $m.app.version }
        }
        if ($why) {
            Write-Warning "$why; using the GitHub API"
            curl.exe -fsSL $releasesApi -o "$tmp\releases.json"
            if ($LASTEXITCODE) { Fail "could not reach the GitHub releases API" }
            $releases = Get-Content -Raw "$tmp\releases.json" | ConvertFrom-Json
            $version = $releases | ForEach-Object { $_.tag_name } |
                Where-Object { $_ -like "$tagPrefix*" } |
                ForEach-Object { $_.Substring($tagPrefix.Length) } |
                Where-Object { $_ -notmatch "-" } |
                Select-Object -First 1
            if (-not $version) { Fail "could not find a stable $tagPrefix* release" }
        }
        Write-Host "Latest version: $version"
    }
    $tag = "$tagPrefix$version"

    $base = if ($env:KIMUN_DOWNLOAD_BASE) { $env:KIMUN_DOWNLOAD_BASE.TrimEnd("/") } else { "https://github.com/$repo/releases/download/$tag" }

    # The release's checksums file, fetched and checked once for both apps.
    $signed = $false
    $sums = "$tmp\checksums-sha256.txt"
    $minisign = Get-Command minisign.exe -ErrorAction SilentlyContinue
    if (-not $signingPubKey) {
        # signing is not live yet
    } elseif (-not $minisign) {
        Write-Warning "minisign is not installed: the release signature was not checked (sha256 only)"
    } else {
        # No -S and no redirects: under Stop, Windows PowerShell 5.1 turns redirected native stderr into an error.
        curl.exe -fsL "$base/checksums-sha256.txt" -o $sums
        $haveSums = -not $LASTEXITCODE
        curl.exe -fsL "$base/checksums-sha256.txt.minisig" -o "$sums.minisig"
        if ($haveSums -and -not $LASTEXITCODE) {
            & $minisign.Source -V -q -P $signingPubKey -m $sums -x "$sums.minisig" | Out-Null
            if ($LASTEXITCODE) { Fail "the signature of checksums-sha256.txt is NOT valid: refusing to install" }
            $signed = $true
        } elseif ($env:KIMUN_VERSION) {
            Write-Warning "this release has no signature (it may predate signing): sha256 only"
        } else {
            Fail "the latest release should be signed but its signature could not be fetched: refusing to install"
        }
    }

    # Download release file $archive and check its checksum: the path of the download.
    # $bin names the app in the errors. With -Package, a missing file names -Tui.
    function Get-Archive($archive, $bin, [switch]$Package) {
    # The manifest names this file's url and sha256: use them, unless the files are being
    # fetched from somewhere else (KIMUN_DOWNLOAD_BASE). A file it does not list is looked
    # for the usual way, so the errors below stay the same.
    $archiveUrl = "$base/$archive"
    $expected = $null
    if ($app -and -not $env:KIMUN_DOWNLOAD_BASE) {
        $entry = $app.assets.PSObject.Properties[$archive]
        if ($entry -and $entry.Value.url -and $entry.Value.sha256) {
            $archiveUrl = $entry.Value.url
            $expected = ([string]$entry.Value.sha256).ToLowerInvariant()
        }
    }

    Write-Host "Downloading $archive..."
    curl.exe -fsSL $archiveUrl -o "$tmp\$archive"
    if ($LASTEXITCODE) {
        # The release is there (its checksums are) but this app's build is not,
        # or the release is so new its files are still being attached.
        # No -S and no 2>$null: under Stop, Windows PowerShell 5.1 turns redirected native stderr into an error.
        # A separate file: $sums may be the signed list the next app is checked against.
        curl.exe -fsL "$base/checksums-sha256.txt" -o "$tmp\listing.txt"
        if (-not $LASTEXITCODE) {
            if ($Package) { Fail "release $version has no desktop app build for $platform. To install the terminal app alone, run: $tuiRetry" }
            if ($bin -eq "kimun-gui") { Fail "release $version has no desktop app build for $platform. Not every release has one yet: see https://github.com/$repo/releases, or pin a release that does with `$env:KIMUN_VERSION" }
            Fail "release $version has no $bin build for $platform (see https://github.com/$repo/releases)"
        }
        Fail "failed to download $archive (is $version a release? A release published minutes ago may still be attaching its files: try again shortly)"
    }

    # Verify the checksum: the signed list when minisign can check it, else the manifest's,
    # else the release's published checksums file (an exact name match). The digest is from
    # .NET (Get-FileHash fails when PowerShell 7 starts 5.1). The signature was checked once, above.
    Write-Host "Verifying checksum..."
    if ($signed) { $expected = $null }   # the signed list is the authority, not the manifest
    if (-not $expected) {
        if (-not (Test-Path $sums)) {
            curl.exe -fsSL "$base/checksums-sha256.txt" -o $sums
            if ($LASTEXITCODE) { Fail "failed to download checksums-sha256.txt" }
        }
        foreach ($line in Get-Content $sums) {
            $f = $line.Trim() -split "\s+", 2
            if ($f.Count -eq 2 -and $f[1].TrimStart("*") -eq $archive) { $expected = $f[0].ToLowerInvariant(); break }
        }
    }
    if (-not $expected) { Fail "no checksum found for $archive" }
    $stream = [IO.File]::OpenRead("$tmp\$archive")
    try { $actual = -join ([Security.Cryptography.SHA256]::Create().ComputeHash($stream) | ForEach-Object { $_.ToString("x2") }) } finally { $stream.Close() }
    if ($actual -ne $expected) { Fail "checksum mismatch for $archive (expected $expected, got $actual)" }
    return "$tmp\$archive"
    }

    # Extract $path into a stage folder named for $name: the folder.
    function Expand-Release($path, $name) {
        Write-Host "Extracting..."
        $stage = Join-Path $tmp "stage-$name"
        New-Item -ItemType Directory -Force $stage | Out-Null
        & $tar -xf $path -C $stage
        if ($LASTEXITCODE) { Fail "failed to extract $(Split-Path -Leaf $path)" }
        return $stage
    }

    # Move $bin.exe from $stage into the folder: the installed exe. A running app's exe can be
    # renamed, not deleted or overwritten: the old one goes aside, and is removed now if it
    # can be, else on the next install.
    function Install-Exe($stage, $bin) {
        New-Item -ItemType Directory -Force $dir | Out-Null
        $exe = Join-Path $dir "$bin.exe"
        Remove-Item -Force "$exe.old" -ErrorAction SilentlyContinue
        if (Test-Path $exe) { Move-Item -Force $exe "$exe.old" }
        # If the new exe cannot move into place, the old one goes back: the command stays.
        try {
            if ($env:KIMUN_TEST_FAIL_MOVE -eq $bin) { throw "the move failed (KIMUN_TEST_FAIL_MOVE)" }
            Move-Item -Force "$stage\$bin.exe" $exe
        } catch {
            $why = $_.Exception.Message
            if (Test-Path "$exe.old") {
                try { Move-Item -Force "$exe.old" $exe } catch { Fail "could not install $bin to $exe ($why), and could not put the old one back from $exe.old" }
                Fail "could not install $bin to $exe ($why). The old $bin.exe is back in place"
            }
            Fail "could not install $bin to $exe ($why)"
        }
        Remove-Item -Force "$exe.old" -ErrorAction SilentlyContinue
        Write-Host "Installed $bin to $exe"
        return $exe
    }

    # Start-menu shortcut to the desktop app's $exe (a terminal app wants a terminal).
    function Add-Shortcut($exe) {
        # A shortcut is a convenience: failing to make one must not fail the install.
        try {
            $programs = [Environment]::GetFolderPath("Programs")
            # Empty when the profile's folders cannot be resolved (a stripped-down account).
            if (-not $programs) { $programs = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs" }
            New-Item -ItemType Directory -Force $programs | Out-Null
            $menu = Join-Path $programs "Kim$([char]0xFC)n.lnk"
            $link = (New-Object -ComObject WScript.Shell).CreateShortcut($menu)
            $link.TargetPath = $exe
            $link.WorkingDirectory = $env:USERPROFILE
            $link.Description = "Kim$([char]0xFC)n notes"
            $link.Save()
            Write-Host "Added a Start-menu shortcut"
        } catch {
            Write-Warning "could not add the Start-menu shortcut: $($_.Exception.Message)"
        }
    }

    # The install marker the app reads, for the folder. "script": an exe that updates itself.
    # "desktop": the desktop app with the terminal app that comes with it, both updated by the
    # desktop app. One marker for both apps. The folder is a TOML literal string (single
    # quotes), so the backslashes need no escaping. A folder with a single quote in it cannot be
    # one: it is a basic string then, with \ and \" escaped (Read-Marker reads both forms).
    function Write-Marker($channel) {
        New-Item -ItemType Directory -Force $configDir | Out-Null
        $dirToml = if ($dir.Contains("'")) { '"' + $dir.Replace('\', '\\').Replace('"', '\"') + '"' } else { "'$dir'" }
        $text = "# Kim$([char]0xFC)n install marker $([char]0x2014) written by install.ps1. Safe to delete; the app will`n" +
            "# then fall back to detecting the install channel from the binary path.`n" +
            "channel = `"$channel`"`n" +
            "install_dir = $dirToml`n" +
            "version = `"$version`"`n"
        [IO.File]::WriteAllText($marker, $text, (New-Object Text.UTF8Encoding $false))
        Write-Host "Wrote install marker: $marker"
    }

    # The folder on the user PATH (the raw value, so %VARIABLES% in it stay unexpanded and
    # keep their type), and on this session's.
    function Add-ToPath {
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Environment", $true)
        try {
            $raw = [string]$key.GetValue("Path", "", [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            $listed = $raw -split ";" | Where-Object { $_.Trim().TrimEnd("\") -ieq $dir.TrimEnd("\") }
            if (-not $listed) {
                $kind = if ($key.GetValueNames() -contains "Path") { $key.GetValueKind("Path") } else { [Microsoft.Win32.RegistryValueKind]::ExpandString }
                $key.SetValue("Path", $(if ($raw) { "$($raw.TrimEnd(';'));$dir" } else { $dir }), $kind)
                # Setting any user variable tells running programs the environment changed.
                [Environment]::SetEnvironmentVariable("KIMUN_INSTALLING", "1", "User")
                [Environment]::SetEnvironmentVariable("KIMUN_INSTALLING", $null, "User")
                Write-Host "Added $dir to your PATH (open a new terminal to use it)"
            }
        } finally {
            $key.Close()
        }
        if (($env:Path -split ";") -notcontains $dir) { $env:Path += ";$dir" }
    }

    # Install one app ($bin is kimun or kimun-gui) from the release resolved above.
    function Install-App($bin) {
        $path = Get-Archive "$bin-$version-$platform.zip" $bin
        $stage = Expand-Release $path $bin
        if (-not (Test-Path "$stage\$bin.exe")) { Fail "binary '$bin.exe' not found in archive" }
        $exe = Install-Exe $stage $bin
        if ($bin -eq "kimun-gui") { Add-Shortcut $exe }
        # The desktop app alone keeps a "desktop" marker for this folder: the terminal app
        # there still comes with it.
        $old = Read-Marker
        $channel = if ($bin -eq "kimun-gui" -and $old.Channel -eq "desktop" -and $old.Dir -ieq $dir.TrimEnd("\", "/")) { "desktop" } else { "script" }
        Write-Marker $channel
        Add-ToPath
        if ($bin -eq "kimun-gui") { Write-Host "Open Kim$([char]0xFC)n from the Start menu, or run: $bin" }
        else { Write-Host "Run '$bin' to start." }
    }

    # Install the desktop package with the terminal app that comes with it, and write the
    # "desktop" marker.
    function Install-Package {
        $archive = "kimun-gui-$version-$platform.zip"
        $path = Get-Archive $archive "kimun-gui" -Package
        $stage = Expand-Release $path "package"
        if (-not (Test-Path "$stage\kimun-gui.exe")) { Fail "binary 'kimun-gui.exe' not found in $archive" }
        if (-not (Test-Path "$stage\kimun.exe")) { Fail "$archive has no terminal app (kimun.exe). To install the terminal app alone, run: $tuiRetry" }
        $gui = Install-Exe $stage "kimun-gui"
        $tuiExe = Install-Exe $stage "kimun"
        Add-Shortcut $gui
        Write-Marker "desktop"
        Add-ToPath
        Write-Host "Open Kim$([char]0xFC)n from the Start menu, or run: kimun-gui. The terminal app is: kimun"
        # Another kimun earlier on PATH hides the one that comes with the desktop app: say so,
        # and leave it alone.
        $first = Get-Command kimun -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($first -and $first.Source -ine $tuiExe) {
            Write-Host ""
            Write-Host "Note: another kimun comes first on your PATH: $($first.Source). The terminal app that comes with the desktop app is $tuiExe."
        }
    }

    # The desktop package with its terminal app, or the one app named. Each must install.
    if ($WantTui -and $WantGui) { Install-Package }
    elseif ($WantTui) { Install-App "kimun" }
    else { Install-App "kimun-gui" }
    Write-Host ""
    Write-Host "Done."
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
} -WantTui ($Tui.IsPresent -or $env:KIMUN_TUI -eq "1" -or $env:KIMUN_TUI -eq "true") -WantGui ($Gui.IsPresent -or $env:KIMUN_GUI -eq "1" -or $env:KIMUN_GUI -eq "true") -WantUninstall ($Uninstall.IsPresent -or $env:KIMUN_UNINSTALL -eq "1" -or $env:KIMUN_UNINSTALL -eq "true")
} finally {
    # Not left behind in the caller's session (the `irm | iex` form runs in it).
    Remove-Item Env:KIMUN_TUI -ErrorAction SilentlyContinue
    Remove-Item Env:KIMUN_GUI -ErrorAction SilentlyContinue
    Remove-Item Env:KIMUN_UNINSTALL -ErrorAction SilentlyContinue
}
