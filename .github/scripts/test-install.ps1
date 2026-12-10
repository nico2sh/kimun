# Self-test for install.ps1 against a fake release served from a local directory
# (file:// URLs, a pinned version): the desktop package with its terminal app, the
# terminal app alone, the desktop app alone and its Start-menu shortcut, the one
# shared folder and marker, the user PATH, a bad checksum, a missing desktop build,
# replacing an exe that is open, and the three ways the script is invoked (file,
# script block, `irm | iex`).
#
# It touches what the installer touches on the machine it runs on: the user PATH in
# the registry and the Start-menu shortcut. So it runs only on CI (or with
# KIMUN_TEST_ALLOW=1) and puts both back when it is done.
#
# Run, once per shell the installer must work in:
#   powershell -NoProfile -ExecutionPolicy Bypass -File .github/scripts/test-install.ps1
#   pwsh -NoProfile -File .github/scripts/test-install.ps1
$ErrorActionPreference = "Stop"

if (-not ($env:CI -or $env:KIMUN_TEST_ALLOW -eq "1")) {
    Write-Host "skipped: this test edits the user PATH and Start menu; set KIMUN_TEST_ALLOW=1 to run it here"
    exit 0
}
if ($env:OS -ne "Windows_NT") { Write-Host "skipped: not Windows"; exit 0 }

$root = Resolve-Path (Join-Path $PSScriptRoot "..\..")
$script = Join-Path $root "install.ps1"
$v = "9.9.9"
$work = Join-Path ([IO.Path]::GetTempPath()) "kimun-test-install-$PID"
New-Item -ItemType Directory -Force $work | Out-Null
$me = (Get-Process -Id $PID).Path   # the shell running this test: the installer runs in the same one

function Fail($why) { throw "FAIL: $why" }
function Ok($what) { Write-Host "ok: $what" }

function Sha256($path) {
    $s = [IO.File]::OpenRead($path)
    try { -join ([Security.Cryptography.SHA256]::Create().ComputeHash($s) | ForEach-Object { $_.ToString("x2") }) } finally { $s.Close() }
}

# A release: both apps' Windows archives (the exe at the archive's root, as
# release-dist.sh packs them) and the checksums file, in sha256sum's format. The
# desktop archive holds both apps, as the real desktop package does.
function New-Release($name, [switch]$NoGui) {
    $out = Join-Path $work $name
    New-Item -ItemType Directory -Force $out | Out-Null
    foreach ($app in @("kimun", "kimun-gui")) {
        if ($NoGui -and $app -eq "kimun-gui") { continue }
        $stage = Join-Path $work "stage-$name-$app"
        New-Item -ItemType Directory -Force $stage | Out-Null
        [IO.File]::WriteAllText((Join-Path $stage "$app.exe"), "$app $name")
        if ($app -eq "kimun-gui") { [IO.File]::WriteAllText((Join-Path $stage "kimun.exe"), "kimun packaged $name") }
        Compress-Archive -Path (Join-Path $stage "*") -DestinationPath (Join-Path $out "$app-$v-windows-x64.zip")
    }
    $lines = Get-ChildItem $out -Filter "*.zip" | ForEach-Object { "$(Sha256 $_.FullName)  $($_.Name)" }
    [IO.File]::WriteAllLines((Join-Path $out "checksums-sha256.txt"), $lines)
    return $out
}

# Run the installer in a child shell, in a fresh home, as the user would. $How picks
# the invocation. Returns the exit code and what it printed.
function Invoke-Install($home_, $rel, $How, [string[]]$Env = @(), [switch]$Unpinned, [switch]$NoDir) {
    New-Item -ItemType Directory -Force $home_ | Out-Null
    $env:USERPROFILE = $home_
    $env:KIMUN_INSTALL_DIR = Join-Path $home_ "bin"
    $env:KIMUN_VERSION = $v
    $env:KIMUN_DOWNLOAD_BASE = "file:///" + ($rel -replace "\\", "/")
    Remove-Item Env:KIMUN_TUI, Env:KIMUN_GUI, Env:KIMUN_UNINSTALL, Env:KIMUN_MANIFEST_URL, Env:KIMUN_RELEASES_API, Env:KIMUN_TEST_FAIL_MOVE -ErrorAction SilentlyContinue
    # Unpinned: the version and the files' urls must come from the manifest (or the API).
    if ($Unpinned) { Remove-Item Env:KIMUN_VERSION, Env:KIMUN_DOWNLOAD_BASE -ErrorAction SilentlyContinue }
    # No KIMUN_INSTALL_DIR: the script finds its folder from the marker (uninstall).
    if ($NoDir) { Remove-Item Env:KIMUN_INSTALL_DIR -ErrorAction SilentlyContinue }
    foreach ($e in $Env) { $k, $val = $e -split "=", 2; Set-Item "Env:$k" $val }
    $q = "'" + ($script -replace "'", "''") + "'"
    $args_ = switch ($How) {
        "file"        { @("-File", $script, "-Tui") }
        "file-both"   { @("-File", $script) }
        "file-tui-gui" { @("-File", $script, "-Tui", "-Gui") }
        "file-gui"    { @("-File", $script, "-Gui") }
        "uninstall"     { @("-File", $script, "-Uninstall") }
        "uninstall-tui" { @("-File", $script, "-Uninstall", "-Tui") }
        "uninstall-gui" { @("-File", $script, "-Uninstall", "-Gui") }
        "uninstall-iex" { @("-Command", "Get-Content -Raw $q | Invoke-Expression") }
        "block-gui"   { @("-Command", "& ([scriptblock]::Create((Get-Content -Raw $q))) -Gui") }
        "iex"         { @("-Command", "Get-Content -Raw $q | Invoke-Expression") }
    }
    # Continue, not Stop: under Stop, Windows PowerShell 5.1 turns the child's stderr
    # (where a `throw` is printed) into a terminating error here.
    $saved = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    $output = & $me -NoProfile -ExecutionPolicy Bypass @args_ 2>&1 | Out-String
    $code = $LASTEXITCODE
    $ErrorActionPreference = $saved
    Remove-Item Env:KIMUN_TUI, Env:KIMUN_GUI, Env:KIMUN_UNINSTALL, Env:KIMUN_MANIFEST_URL, Env:KIMUN_RELEASES_API -ErrorAction SilentlyContinue
    return [pscustomobject]@{ Code = $code; Output = $output }
}

function FileUrl($path) { "file:///" + ($path -replace "\\", "/") }

function Get-RawUserPath {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Environment", $false)
    try { [string]$key.GetValue("Path", "", [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) } finally { $key.Close() }
}

$menuDir = [Environment]::GetFolderPath("Programs")
# The installer runs with a fake USERPROFILE, where .NET may not resolve this folder:
# it then falls back to %APPDATA%. The test looks in the same place.
if (-not $menuDir) { $menuDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs" }
$shortcut = Join-Path $menuDir "Kim$([char]0xFC)n.lnk"
$pathBefore = Get-RawUserPath
$pathKindBefore = $null
$k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Environment", $false)
if ($k.GetValueNames() -contains "Path") { $pathKindBefore = $k.GetValueKind("Path") }
$k.Close()
$shortcutBefore = Test-Path $shortcut
$userprofile = $env:USERPROFILE

try {
    $rel = New-Release "rel"

    # 1. The terminal app: its exe and the marker, no desktop shortcut.
    $h = Join-Path $work "h1"
    $r = Invoke-Install $h $rel "file"
    if ($r.Code -ne 0) { Fail "terminal install exited $($r.Code):`n$($r.Output)" }
    $dir = Join-Path $h "bin"
    if (-not (Test-Path "$dir\kimun.exe")) { Fail "terminal exe not installed" }
    if (Test-Path "$dir\kimun-gui.exe") { Fail "the terminal install put kimun-gui.exe in place" }
    $marker = Join-Path $h "kimun\install.toml"
    $m = Get-Content -Raw $marker
    if ($m -notmatch 'channel = "script"') { Fail "marker channel: $m" }
    if ($m -notmatch "version = `"$v`"") { Fail "marker version: $m" }
    if ($m -notmatch [regex]::Escape("install_dir = '$dir'")) { Fail "marker install_dir: $m" }
    if (-not $shortcutBefore -and (Test-Path $shortcut)) { Fail "the terminal install made a Start-menu shortcut" }
    if ($r.Output -match "kimun-gui-$v") { Fail "-Tui downloaded the desktop archive:`n$($r.Output)" }
    Ok "terminal app: exe + marker, no shortcut, no desktop archive"

    # 2. The desktop app, by file switch: into the same folder, same marker, with a shortcut.
    $r = Invoke-Install $h $rel "file-gui"
    if ($r.Code -ne 0) { Fail "desktop install exited $($r.Code):`n$($r.Output)" }
    if (-not (Test-Path "$dir\kimun-gui.exe")) { Fail "desktop exe not installed" }
    if (-not (Test-Path "$dir\kimun.exe")) { Fail "the desktop install removed kimun.exe" }
    if (-not (Test-Path $shortcut)) { Fail "no Start-menu shortcut" }
    $target = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut).TargetPath
    if ($target -ne "$dir\kimun-gui.exe") { Fail "shortcut points at $target" }
    if ((Get-Content -Raw $marker) -notmatch [regex]::Escape("install_dir = '$dir'")) { Fail "marker lost its folder" }
    Ok "desktop app: same folder and marker, Start-menu shortcut to the exe"

    # 3. The folder is on the user PATH, once, and the value's kind is kept.
    $listed = @((Get-RawUserPath) -split ";" | Where-Object { $_.TrimEnd("\") -ieq $dir })
    if ($listed.Count -ne 1) { Fail "PATH lists the folder $($listed.Count) times" }
    if ($pathKindBefore -and ([Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Environment").GetValueKind("Path") -ne $pathKindBefore)) { Fail "PATH changed its value kind" }
    Ok "PATH: the folder once, value kind kept"

    # 4. The other invocations: a script block with -Gui, `irm | iex` bare, `irm | iex` with KIMUN_GUI=1.
    foreach ($case in @(
            @{ How = "block-gui"; Env = @(); Exe = "kimun-gui.exe"; Name = "script block -Gui" },
            @{ How = "iex"; Env = @("KIMUN_TUI=1"); Exe = "kimun.exe"; Name = "iex with KIMUN_TUI=1" },
            @{ How = "iex"; Env = @("KIMUN_GUI=1"); Exe = "kimun-gui.exe"; Name = "iex with KIMUN_GUI=1" })) {
        $hc = Join-Path $work ("h4-" + ($case.Name -replace "\W", ""))
        $r = Invoke-Install $hc $rel $case.How $case.Env
        if ($r.Code -ne 0) { Fail "$($case.Name) exited $($r.Code):`n$($r.Output)" }
        $other = if ($case.Exe -eq "kimun.exe") { "kimun-gui.exe" } else { "kimun.exe" }
        if (-not (Test-Path (Join-Path $hc "bin\$($case.Exe)"))) { Fail "$($case.Name): $($case.Exe) not installed" }
        if (Test-Path (Join-Path $hc "bin\$other")) { Fail "$($case.Name): $other installed too" }
    }
    Ok "invoked as a script block, as irm | iex, and with KIMUN_TUI=1 or KIMUN_GUI=1"

    # 5. A bad checksum: refused, nothing replaced.
    $bad = New-Release "bad"
    $sums = Join-Path $bad "checksums-sha256.txt"
    [IO.File]::WriteAllLines($sums, @(Get-Content $sums | ForEach-Object { "0" * 64 + "  " + ($_ -split "\s+", 2)[1] }))
    $h5 = Join-Path $work "h5"
    $r = Invoke-Install $h5 $bad "file"
    if ($r.Code -eq 0) { Fail "a bad checksum was accepted" }
    if ($r.Output -notmatch "checksum mismatch") { Fail "bad checksum said: $($r.Output)" }
    if (Test-Path (Join-Path $h5 "bin\kimun.exe")) { Fail "a bad checksum still installed the exe" }
    Ok "bad checksum: refused, nothing installed"

    # 6. A release with no desktop build: the message says so, not a bare 404.
    $nogui = New-Release "nogui" -NoGui
    $r = Invoke-Install (Join-Path $work "h6") $nogui "file-gui"
    if ($r.Code -eq 0) { Fail "a missing desktop build was accepted" }
    if ($r.Output -notmatch "no desktop app build") { Fail "missing desktop build said: $($r.Output)" }
    Ok "no desktop build: a plain message"

    # 7. Updating while the app is open: a running exe can be renamed, not deleted.
    $rel2 = New-Release "rel2"
    $exe = "$dir\kimun.exe"
    $open = New-Object IO.FileStream($exe, [IO.FileMode]::Open, [IO.FileAccess]::Read, ([IO.FileShare]::Read -bor [IO.FileShare]::Delete))
    try {
        $r = Invoke-Install $h $rel2 "file"
    } finally {
        $open.Close()
    }
    if ($r.Code -ne 0) { Fail "the update over an open exe exited $($r.Code):`n$($r.Output)" }
    if ((Get-Content -Raw $exe) -ne "kimun rel2") { Fail "the open exe was not replaced" }
    $r = Invoke-Install $h $rel2 "file"
    if ($r.Code -ne 0) { Fail "the next install exited $($r.Code):`n$($r.Output)" }
    if (Test-Path "$exe.old") { Fail "the old exe was not cleaned up by the next install" }
    Ok "update over an open exe: replaced, old one removed next time"

    # The new exe fails to move into place: the old one goes back, and the error says so.
    $r = Invoke-Install $h $rel "file" -Env @("KIMUN_TEST_FAIL_MOVE=kimun")
    if ($r.Code -eq 0) { Fail "a failed move into place exited 0:`n$($r.Output)" }
    if ((Get-Content -Raw $exe) -ne "kimun rel2") { Fail "a failed move did not put the old exe back" }
    if (Test-Path "$exe.old") { Fail "a failed move left $exe.old" }
    if ($r.Output -notmatch "back\s+in\s+place") { Fail "a failed move does not say the old exe is back:`n$($r.Output)" }
    Ok "a failed move into place puts the old exe back"

    # 8. The release manifest (latest.json, built by release_manifest.py) and the API fallback.
    # No network: the manifest and the fake API are files, and the real generator writes the manifest.
    $py = @("python3", "python") | Where-Object { Get-Command $_ -ErrorAction SilentlyContinue } | Select-Object -First 1
    if (-not $py) {
        Write-Host "skipped: the manifest tests need python (the manifest generator)"
    } else {
        $assets = @(Get-ChildItem (Join-Path $work "rel") | Sort-Object Name | ForEach-Object { @{ name = $_.Name; browser_download_url = (FileUrl $_.FullName) } })
        $releases = @(, @(@{ tag_name = "kimun-notes-v$v"; draft = $false; published_at = "2026-01-01T00:00:00Z"; html_url = "https://example.test/$v"; assets = $assets }))
        $releasesJson = Join-Path $work "releases.json"
        [IO.File]::WriteAllText($releasesJson, (ConvertTo-Json -InputObject $releases -Depth 8), (New-Object Text.UTF8Encoding $false))
        $manifest = Join-Path $work "latest.json"
        $saved = $ErrorActionPreference; $ErrorActionPreference = "Continue"
        & $py -I (Join-Path $root ".github\scripts\release_manifest.py") $releasesJson $manifest *> $null
        $ErrorActionPreference = $saved
        if (-not (Test-Path $manifest)) { Fail "the manifest generator wrote nothing" }

        $noApi = FileUrl (Join-Path $work "no-such-api.json")
        $h8 = Join-Path $work "m1"
        $r = Invoke-Install $h8 $rel "file" @("KIMUN_MANIFEST_URL=$(FileUrl $manifest)", "KIMUN_RELEASES_API=$noApi") -Unpinned
        if ($r.Code -ne 0) { Fail "install from the manifest exited $($r.Code):`n$($r.Output)" }
        if (-not (Test-Path (Join-Path $h8 "bin\kimun.exe"))) { Fail "manifest install: no exe" }
        if ((Get-Content -Raw (Join-Path $h8 "kimun\install.toml")) -notmatch "version = `"$v`"") { Fail "manifest install: marker version" }
        if ($r.Output -match "using\s+the\s+GitHub\s+API") { Fail "manifest install fell back: $($r.Output)" }
        $h8g = Join-Path $work "m1g"
        $r = Invoke-Install $h8g $rel "file-gui" @("KIMUN_MANIFEST_URL=$(FileUrl $manifest)", "KIMUN_RELEASES_API=$noApi") -Unpinned
        if ($r.Code -ne 0) { Fail "desktop install from the manifest exited $($r.Code):`n$($r.Output)" }
        if (-not (Test-Path (Join-Path $h8g "bin\kimun-gui.exe"))) { Fail "manifest install: no desktop exe" }
        Ok "manifest: the version, the urls and the checksum come from it, no API call"

        # Its sha256 is the one enforced: change it and the install is refused.
        $bad = Join-Path $work "bad.json"
        $zeros = "0" * 64
        [IO.File]::WriteAllText($bad, ((Get-Content -Raw $manifest) -replace '"sha256": "[0-9a-f]+"', "`"sha256`": `"$zeros`""), (New-Object Text.UTF8Encoding $false))
        $h9 = Join-Path $work "m2"
        $r = Invoke-Install $h9 $rel "file" @("KIMUN_MANIFEST_URL=$(FileUrl $bad)", "KIMUN_RELEASES_API=$noApi") -Unpinned
        if ($r.Code -eq 0) { Fail "a wrong manifest checksum was accepted" }
        if ($r.Output -notmatch "checksum mismatch") { Fail "wrong manifest checksum said: $($r.Output)" }
        if (Test-Path (Join-Path $h9 "bin\kimun.exe")) { Fail "a wrong manifest checksum still installed" }
        Ok "manifest: its checksum is enforced"

        # Fallback: unreachable, another schema, no app in it. A warning, then the API (a file).
        $api = Join-Path $work "api.json"
        [IO.File]::WriteAllText($api, "[{`"tag_name`":`"kimun_core-v9.0.0`"},{`"tag_name`":`"kimun-notes-v$v-beta.1`"},{`"tag_name`":`"kimun-notes-v$v`"}]", (New-Object Text.UTF8Encoding $false))
        $schema2 = Join-Path $work "schema2.json"
        [IO.File]::WriteAllText($schema2, ((Get-Content -Raw $manifest) -replace '"schema": 1', '"schema": 2'), (New-Object Text.UTF8Encoding $false))
        $empty = Join-Path $work "empty.json"
        [IO.File]::WriteAllText($empty, "{`n  `"schema`": 1`n}`n", (New-Object Text.UTF8Encoding $false))
        # A warning longer than the console is wrapped by PowerShell's host (a newline mid-sentence),
        # so the matches here take any whitespace between the words.
        $i = 0
        foreach ($case in @(
                @{ Name = "unreachable"; Url = (FileUrl (Join-Path $work "no-such-manifest.json")); Why = "cannot reach" },
                @{ Name = "schema"; Url = (FileUrl $schema2); Why = "format" },
                @{ Name = "empty"; Url = (FileUrl $empty); Why = "names no app release" })) {
            $i++
            $hf = Join-Path $work "fb$i"
            $r = Invoke-Install $hf $rel "file" @("KIMUN_MANIFEST_URL=$($case.Url)", "KIMUN_RELEASES_API=$(FileUrl $api)", "KIMUN_DOWNLOAD_BASE=$(FileUrl $rel)") -Unpinned
            if ($r.Code -ne 0) { Fail "fallback ($($case.Name)) exited $($r.Code):`n$($r.Output)" }
            if ($r.Output -notmatch "$($case.Why)[\s\S]*using\s+the\s+GitHub\s+API") { Fail "fallback ($($case.Name)) did not say why: $($r.Output)" }
            if (-not (Test-Path (Join-Path $hf "bin\kimun.exe"))) { Fail "fallback ($($case.Name)): no exe" }
            if ((Get-Content -Raw (Join-Path $hf "kimun\install.toml")) -notmatch "version = `"$v`"") { Fail "fallback ($($case.Name)): marker version" }
        }
        Ok "manifest unreachable, unknown or empty: a warning, then the GitHub API"

        # With nothing to fall back to either, the failure says so.
        $r = Invoke-Install (Join-Path $work "m3") $rel "file" @("KIMUN_MANIFEST_URL=$(FileUrl (Join-Path $work 'no-such-manifest.json'))", "KIMUN_RELEASES_API=$noApi") -Unpinned
        if ($r.Code -eq 0) { Fail "installed with no manifest and no API" }
        if ($r.Output -notmatch "could not reach the GitHub releases API") { Fail "no manifest, no API said: $($r.Output)" }
        Ok "no manifest and no API: a plain error"
    }
    # 9. The release signature. The runner has no minisign (the shell installers' tests cover
    # the check itself), so this is the policy around it: with a key pinned and no minisign, the
    # install goes on on its sha256 with a warning; with no key pinned, quietly.
    if (Get-Command minisign.exe -ErrorAction SilentlyContinue) {
        Write-Host "skipped: minisign is installed here, the no-minisign cases do not apply"
    } else {
        $savedScript = $script
        foreach ($case in @(@("on", $true), @("off", $false))) {
            $patched = Join-Path $work "install-$($case[0]).ps1"
            $pinned = if ($case[1]) { "AAAA" } else { "" }
            [IO.File]::WriteAllText($patched, ((Get-Content -Raw $savedScript) -replace '(?m)^\$signingPubKey = ".*"\r?$', "`$signingPubKey = `"$pinned`""), (New-Object Text.UTF8Encoding $false))
            if ($case[1] -and (Get-Content -Raw $patched) -notmatch 'signingPubKey = "AAAA"') { Fail "the test could not set signingPubKey in the script copy" }
            $script = $patched
            $r = Invoke-Install (Join-Path $work "sg-$($case[0])") $rel "file"
            $script = $savedScript
            if ($r.Code -ne 0) { Fail "no minisign, signing $($case[0]): exited $($r.Code):`n$($r.Output)" }
            $warned = $r.Output -match "minisign\s+is\s+not\s+installed"
            if ($warned -ne $case[1]) { Fail "no minisign, signing $($case[0]): warned=$warned, wanted $($case[1]):`n$($r.Output)" }
        }
        Ok "without minisign: a pinned key warns that the signature was not checked, no key is quiet"
    }
    # 13. -Uninstall: removes what the installer put in place, from the folder the marker names (no
    # KIMUN_INSTALL_DIR), keeps the user's configuration, keeps the marker while the other app is there.
    $hu = Join-Path $work "un1"
    $r = Invoke-Install $hu $rel "file"; if ($r.Code -ne 0) { Fail "uninstall setup (terminal) exited $($r.Code):`n$($r.Output)" }
    $r = Invoke-Install $hu $rel "file-gui"; if ($r.Code -ne 0) { Fail "uninstall setup (desktop) exited $($r.Code):`n$($r.Output)" }
    $udir = Join-Path $hu "bin"; $umarker = Join-Path $hu "kimun\install.toml"
    [IO.File]::WriteAllText((Join-Path $hu "kimun\config.toml"), "keep = 'me'")
    $r = Invoke-Install $hu $rel "uninstall-tui" -NoDir
    if ($r.Code -ne 0) { Fail "terminal uninstall exited $($r.Code):`n$($r.Output)" }
    if (Test-Path "$udir\kimun.exe") { Fail "uninstall left kimun.exe" }
    if (-not (Test-Path "$udir\kimun-gui.exe")) { Fail "the terminal uninstall removed the desktop app" }
    if (-not (Test-Path $umarker)) { Fail "the marker went while the desktop app is still installed" }
    Ok "-Uninstall -Tui: removes the terminal app only; the marker stays for the desktop app"
    $r = Invoke-Install $hu $rel "uninstall-gui" -NoDir
    if ($r.Code -ne 0) { Fail "desktop uninstall exited $($r.Code):`n$($r.Output)" }
    if (Test-Path "$udir\kimun-gui.exe") { Fail "uninstall left kimun-gui.exe" }
    if (Test-Path $shortcut) { Fail "uninstall left the Start-menu shortcut" }
    if (Test-Path $umarker) { Fail "the marker stayed after both apps were removed" }
    if (@((Get-RawUserPath) -split ";" | Where-Object { $_.TrimEnd("\") -ieq $udir }).Count -ne 0) { Fail "uninstall left the folder on the PATH" }
    if (Test-Path $udir) { Fail "uninstall left the empty folder" }
    if ((Get-Content -Raw (Join-Path $hu "kimun\config.toml")) -notmatch "keep") { Fail "uninstall touched the configuration" }
    Ok "-Uninstall -Gui: exe, shortcut, then marker, PATH entry and folder; configuration kept"
    $r = Invoke-Install $hu $rel "uninstall" -NoDir
    if ($r.Code -ne 0 -or $r.Output -notmatch "Nothing to remove") { Fail "a second uninstall: exit $($r.Code):`n$($r.Output)" }
    Ok "-Uninstall with nothing installed: a plain message, exit 0"
    $r = Invoke-Install $hu $rel "file"; if ($r.Code -ne 0) { Fail "reinstall exited $($r.Code):`n$($r.Output)" }
    $r = Invoke-Install $hu $rel "uninstall-iex" -NoDir -Env @("KIMUN_UNINSTALL=1")
    if ($r.Code -ne 0 -or (Test-Path "$udir\kimun.exe")) { Fail "KIMUN_UNINSTALL=1 with irm | iex: exit $($r.Code):`n$($r.Output)" }
    Ok "KIMUN_UNINSTALL=1 works for the irm | iex form"
    # The marker belongs to the install it names: uninstalling another folder leaves it.
    $hm = Join-Path $work "un2"; $mcustom = Join-Path $hm "custom"
    $r = Invoke-Install $hm $rel "file"; if ($r.Code -ne 0) { Fail "marker test setup (terminal) exited $($r.Code):`n$($r.Output)" }
    $r = Invoke-Install $hm $rel "file-gui" -Env @("KIMUN_INSTALL_DIR=$mcustom"); if ($r.Code -ne 0) { Fail "marker test setup (desktop) exited $($r.Code):`n$($r.Output)" }
    $r = Invoke-Install $hm $rel "uninstall"
    if ($r.Code -ne 0) { Fail "uninstall of the other folder exited $($r.Code):`n$($r.Output)" }
    if (Test-Path (Join-Path $hm "bin\kimun.exe")) { Fail "uninstall left kimun.exe" }
    if (-not (Test-Path (Join-Path $hm "kimun\install.toml"))) { Fail "uninstalling another folder removed the marker of the desktop app" }
    if (-not (Test-Path (Join-Path $mcustom "kimun-gui.exe"))) { Fail "uninstalling another folder touched the desktop app" }
    Ok "-Uninstall: the marker of an install in another folder stays"
    $r = Invoke-Install $hm $rel "uninstall-gui" -NoDir
    if ($r.Code -ne 0 -or (Test-Path (Join-Path $mcustom "kimun-gui.exe"))) { Fail "uninstall from the marker's folder: exit $($r.Code):`n$($r.Output)" }
    # 14. The default run installs the desktop package with its terminal app; -Tui / -Gui select.
    $hd = Join-Path $work "d1"
    $r = Invoke-Install $hd $rel "file-both"
    if ($r.Code -ne 0) { Fail "a default install exited $($r.Code):`n$($r.Output)" }
    if (-not (Test-Path "$hd\bin\kimun.exe") -or -not (Test-Path "$hd\bin\kimun-gui.exe")) { Fail "a default install did not install both apps:`n$($r.Output)" }
    if (-not (Test-Path $shortcut)) { Fail "a default install made no Start-menu shortcut" }
    if ((Get-Content -Raw "$hd\bin\kimun.exe") -notmatch "packaged") { Fail "a default install took kimun.exe from elsewhere than the desktop archive" }
    if ($r.Output -match "Downloading kimun-$v") { Fail "a default install downloaded the terminal archive:`n$($r.Output)" }
    $m = Get-Content -Raw (Join-Path $hd "kimun\install.toml")
    if ($m -notmatch 'channel = "desktop"') { Fail "a default install did not write channel desktop: $m" }
    Ok "default: both apps from the desktop archive, marker desktop, with the shortcut"
    $hd = Join-Path $work "d2"
    $r = Invoke-Install $hd $nogui "file-both"
    if ($r.Code -eq 0) { Fail "a default install succeeded with no desktop build:`n$($r.Output)" }
    if ((Test-Path "$hd\bin\kimun.exe") -or (Test-Path "$hd\bin\kimun-gui.exe")) { Fail "no desktop build: something was installed" }
    if ($r.Output -notmatch "-Tui") { Fail "no desktop build: the error does not name -Tui:`n$($r.Output)" }
    Ok "default with no desktop build: an error that names -Tui, nothing installed"
    $r = Invoke-Install (Join-Path $work "d3") $nogui "file-tui-gui"
    if ($r.Code -eq 0) { Fail "-Tui -Gui succeeded without a desktop build" }
    Ok "-Tui -Gui: both must install"
    $r = Invoke-Install (Join-Path $work "d4") $rel "file-tui-gui"
    if ($r.Code -ne 0 -or -not (Test-Path (Join-Path $work "d4\bin\kimun-gui.exe")) -or -not (Test-Path (Join-Path $work "d4\bin\kimun.exe"))) { Fail "-Tui -Gui on a full release:`n$($r.Output)" }
    Ok "-Tui -Gui: both installed"
    $r = Invoke-Install $hd $rel "uninstall" -NoDir
    if ($r.Code -ne 0 -or (Test-Path "$hd\bin\kimun.exe")) { Fail "a bare -Uninstall left the terminal app in d2:`n$($r.Output)" }
    if (Test-Path (Join-Path $env:USERPROFILE "kimun\install.toml")) { Fail "a bare -Uninstall left the marker in d2" }
    $r = Invoke-Install (Join-Path $work "d4") $rel "uninstall" -NoDir
    if ($r.Code -ne 0 -or (Test-Path (Join-Path $work "d4\bin\kimun.exe")) -or (Test-Path (Join-Path $work "d4\bin\kimun-gui.exe"))) { Fail "a bare -Uninstall left an app:`n$($r.Output)" }
    Ok "-Uninstall with no option removes both apps"
    # A default run over a script install: kimun.exe is replaced by the packaged one, the marker says desktop.
    $hu2 = Join-Path $work "d5"
    $r = Invoke-Install $hu2 $rel "file"
    if ($r.Code -ne 0) { Fail "-Tui install for the default-over-script test:`n$($r.Output)" }
    $r = Invoke-Install $hu2 $rel "file-both"
    if ($r.Code -ne 0) { Fail "a default run over a script install exited $($r.Code):`n$($r.Output)" }
    if ((Get-Content -Raw "$hu2\bin\kimun.exe") -notmatch "packaged") { Fail "the script kimun.exe was not replaced by the packaged one" }
    if ((Get-Content -Raw (Join-Path $hu2 "kimun\install.toml")) -notmatch 'channel = "desktop"') { Fail "the marker did not change to desktop" }
    Ok "default over a script install: kimun.exe replaced, the marker says desktop"
    # -Gui alone keeps a desktop marker for the same folder.
    $r = Invoke-Install $hu2 $rel "file-gui"
    if ($r.Code -ne 0) { Fail "-Gui over a desktop install exited $($r.Code):`n$($r.Output)" }
    if ((Get-Content -Raw (Join-Path $hu2 "kimun\install.toml")) -notmatch 'channel = "desktop"') { Fail "-Gui changed a desktop marker" }
    Ok "-Gui alone keeps an existing desktop marker"
    # -Uninstall -Gui with a desktop marker removes the owned kimun.exe too.
    $r = Invoke-Install $hu2 $rel "uninstall-gui" -NoDir
    if ($r.Code -ne 0) { Fail "-Uninstall -Gui of a desktop install exited $($r.Code):`n$($r.Output)" }
    if ((Test-Path "$hu2\bin\kimun-gui.exe") -or (Test-Path "$hu2\bin\kimun.exe")) { Fail "-Uninstall -Gui left the owned kimun.exe" }
    if (Test-Path (Join-Path $hu2 "kimun\install.toml")) { Fail "-Uninstall -Gui left the desktop marker" }
    Ok "-Uninstall -Gui with a desktop marker: kimun.exe goes too"
    # A tampered desktop package: the checksum error shows, nothing is installed.
    $badgui = New-Release "badgui"
    [IO.File]::AppendAllText((Join-Path $badgui "kimun-gui-$v-windows-x64.zip"), "tampered")
    $r = Invoke-Install (Join-Path $work "d6") $badgui "file-both"
    if ($r.Code -eq 0) { Fail "a tampered desktop package installed:`n$($r.Output)" }
    if ($r.Output -notmatch "checksum mismatch") { Fail "the checksum error is not shown:`n$($r.Output)" }
    if ((Test-Path (Join-Path $work "d6\bin\kimun-gui.exe")) -or (Test-Path (Join-Path $work "d6\bin\kimun.exe"))) { Fail "tampered desktop package: something was installed" }
    Ok "default: a tampered desktop package installs nothing"
    # Another kimun.exe first on PATH: a default run says so and removes nothing.
    $other = Join-Path $work "otherkimundir"
    New-Item -ItemType Directory -Force $other | Out-Null
    [IO.File]::WriteAllText((Join-Path $other "kimun.exe"), "other")
    $savedPath = $env:Path
    $env:Path = "$other;$env:Path"
    try { $r = Invoke-Install (Join-Path $work "d7") $rel "file-both" } finally { $env:Path = $savedPath }
    if ($r.Code -ne 0) { Fail "a default run with another kimun on PATH exited $($r.Code):`n$($r.Output)" }
    # The host wraps long lines, also inside a path: match the parts, not the whole line.
    if ($r.Output -notmatch "another\s+kimun\s+comes\s+first" -or $r.Output -notmatch "otherkimundir") { Fail "no note about the other kimun:`n$($r.Output)" }
    if (-not (Test-Path (Join-Path $other "kimun.exe"))) { Fail "the other kimun.exe was removed" }
    Ok "default: another kimun first on PATH gets a note and stays"
    # A user folder with a non-ASCII letter and an apostrophe: the marker is written and read
    # back as UTF-8 and stays valid TOML, so -Gui keeps the desktop channel and -Uninstall -Gui
    # finds the owned kimun.exe.
    $hq = Join-Path $work "Jos$([char]0xE9) O'Brien"
    $r = Invoke-Install $hq $rel "file-both"
    if ($r.Code -ne 0) { Fail "a default install into $hq exited $($r.Code):`n$($r.Output)" }
    $r = Invoke-Install $hq $rel "file-gui"
    if ($r.Code -ne 0) { Fail "-Gui into $hq exited $($r.Code):`n$($r.Output)" }
    $mq = [IO.File]::ReadAllText((Join-Path $hq "kimun\install.toml"), [Text.Encoding]::UTF8)
    if ($mq -notmatch 'channel = "desktop"') { Fail "-Gui into $hq lost the desktop channel: $mq" }
    $r = Invoke-Install $hq $rel "uninstall-gui" -NoDir
    if ($r.Code -ne 0 -or (Test-Path (Join-Path $hq "bin\kimun.exe"))) { Fail "-Uninstall -Gui in $hq left kimun.exe:`n$($r.Output)" }
    Ok "a folder with a non-ASCII letter and an apostrophe: the marker reads back"
} finally {
    # Put back what was changed on this machine.
    $env:USERPROFILE = $userprofile
    foreach ($n in "KIMUN_INSTALL_DIR", "KIMUN_VERSION", "KIMUN_DOWNLOAD_BASE", "KIMUN_TUI", "KIMUN_GUI", "KIMUN_UNINSTALL", "KIMUN_MANIFEST_URL", "KIMUN_RELEASES_API") { Remove-Item "Env:$n" -ErrorAction SilentlyContinue }
    if (-not $shortcutBefore) { Remove-Item -Force $shortcut -ErrorAction SilentlyContinue }
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Environment", $true)
    try {
        if ($pathKindBefore) { $key.SetValue("Path", $pathBefore, $pathKindBefore) }
        else { $key.DeleteValue("Path", $false) }
    } finally { $key.Close() }
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
Write-Host "all install.ps1 tests passed"
