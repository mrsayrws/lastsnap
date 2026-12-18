# Publishes LastSnap: creates the GitHub repository if needed, pushes `main`,
# creates the v0.1.0 release with the installers, and enables GitHub Pages
# from /docs.
#
# Usage:
#   $env:LASTSNAP_GH_PAT = "github_pat_..."     # or $env:GITHUB_TOKEN
#   powershell -ExecutionPolicy Bypass -File scripts\publish.ps1
#
# The token needs these fine-grained permissions on the target repository:
#   Contents: Read and write, Administration: Read and write,
#   Pages: Read and write, Workflows: Read and write (optional).
# The repository links in README.md, docs/, Cargo.toml and src/ point to
# mrsayrws/lastsnap. If you pass -Owner for a different account/org, update
# those links first.

param(
    [string]$Owner = "mrsayrws",
    [string]$Repo = "lastsnap",
    [string]$Tag = "v0.1.0",
    [string]$ReleaseName = "LastSnap v0.1.0",
    [string]$Dist = (Join-Path $PSScriptRoot "..\dist"),
    [switch]$SkipPages
)

$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$token = $env:LASTSNAP_GH_PAT
if (-not $token) { $token = $env:GITHUB_TOKEN }
if (-not $token) {
    throw "No GitHub token found. Set LASTSNAP_GH_PAT (or GITHUB_TOKEN) to a PAT with repo + Pages access, then run this script again."
}

$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$Dist = (Resolve-Path $Dist).Path
$api = "https://api.github.com"
$headers = @{
    Authorization          = "Bearer $token"
    Accept                 = "application/vnd.github+json"
    "X-GitHub-Api-Version" = "2022-11-28"
    "User-Agent"           = "LastSnap-Publish"
}

function Invoke-GH {
    param([string]$Method, [string]$Path, $Body = $null)
    $uri = if ($Path.StartsWith("http")) { $Path } else { "$api$Path" }
    $req = @{ Method = $Method; Uri = $uri; Headers = $headers }
    if ($null -ne $Body) {
        $req.ContentType = "application/json; charset=utf-8"
        $req.Body = [Text.Encoding]::UTF8.GetBytes(($Body | ConvertTo-Json -Depth 8))
    }
    Invoke-RestMethod @req
}

function Get-Status($err) {
    try { return [int]$err.Exception.Response.StatusCode } catch { return 0 }
}

# ---------------------------------------------------------------- identity --
$me = Invoke-GH GET "/user"
Write-Host "Authenticated as $($me.login)"

if ($Owner -ne "mrsayrws" -or $Repo -ne "lastsnap") {
    Write-Warning "Publishing to $Owner/$Repo, but the app, website and README link to mrsayrws/lastsnap. Update those links before releasing."
}

# ------------------------------------------------------------------- repo ---
$repoExists = $true
try { $null = Invoke-GH GET "/repos/$Owner/$Repo" }
catch { if ((Get-Status $_) -eq 404) { $repoExists = $false } else { throw } }

if (-not $repoExists) {
    $pagesBase = if ($Repo -ieq "$Owner.github.io") { "https://$($Owner.ToLower()).github.io/" } else { "https://$($Owner.ToLower()).github.io/$Repo/" }
    $body = @{
        name         = $Repo
        description  = "The last screenshot app you'll ever need. Native Rust region capture, annotation, Windows OCR and a clipboard palette for Windows 10 and 11."
        homepage     = $pagesBase
        private      = $false
        has_issues   = $true
        has_wiki     = $false
        has_projects = $false
        auto_init    = $false
    }
    if ($me.login -ieq $Owner) {
        $null = Invoke-GH POST "/user/repos" $body
    } else {
        try { $null = Invoke-GH POST "/orgs/$Owner/repos" $body }
        catch {
            throw "Could not create $Owner/$Repo. Make sure '$($me.login)' may create repositories in '$Owner' (create the organization first, or grant the token access to it)."
        }
    }
    Write-Host "Created repository $Owner/$Repo"
} else {
    Write-Host "Repository $Owner/$Repo already exists"
}

# -------------------------------------------------------------- git push ----
Push-Location $root
try {
    if (-not (Test-Path ".git")) {
        git init -b main | Out-Null
    }
    if (-not (git config user.email)) { git config user.email "lastsnap@users.noreply.github.com" }
    if (-not (git config user.name)) { git config user.name "LastSnap contributors" }
    $null = git rev-parse --verify HEAD 2>$null
    if ($LASTEXITCODE -ne 0) { throw "No commits in $root yet. Commit the project before publishing." }

    $webUrl = "https://github.com/$Owner/$Repo.git"
    $remotes = @(git remote)
    if ($remotes -contains "origin") { git remote set-url origin $webUrl | Out-Null }
    else { git remote add origin $webUrl | Out-Null }

    Write-Host "Pushing main to $Owner/$Repo ..."
    $pushUrl = "https://x-access-token:$token@github.com/$Owner/$Repo.git"
    # git writes progress and "To https://..." to stderr; keep that from
    # tripping $ErrorActionPreference = Stop and rely on the exit code instead.
    $ErrorActionPreference = "Continue"
    git push $pushUrl "HEAD:refs/heads/main" 2>&1 | ForEach-Object { $_ -replace [regex]::Escape($token), "***" } | Out-Host
    $pushCode = $LASTEXITCODE
    $ErrorActionPreference = "Stop"
    if ($pushCode -ne 0) { throw "git push failed." }
} finally {
    Pop-Location
}

# ---------------------------------------------------------------- release ---
$notes = @"
**The last screenshot app you'll ever need.**

LastSnap is a native Rust screenshot, annotation and OCR tool for Windows 10 and 11. Press ``Ctrl+Shift+S``, drag a region, mark it up in Arabic or English, and copy the text straight out of any image - offline and in milliseconds.

## Downloads

| File | Size | What it is |
|:--|:--|:--|
| ``LastSnap-Setup-0.1.0.exe`` | 14.5 MB | Installer - installs for all users into Program Files (one admin prompt, or pick Just me for a per-user install with no prompt), adds LastSnap Settings to the Start menu and Windows Settings, runs in the background, optional Windows replacements, clean uninstall. |
| ``LastSnap.exe`` | 8.9 MB | Portable app - run it from any folder. |
| ``SHA256SUMS.txt`` | - | SHA-256 checksums for both files. |

## Highlights

- **Installed like a Windows feature:** all-users install into ``%ProgramFiles%\LastSnap``, Start menu folder with **LastSnap**, **LastSnap Settings** and **Uninstall LastSnap**, Windows Settings > Apps > LastSnap > Modify opens LastSnap Settings, and LastSnap keeps running in the background after closing its window so ``Ctrl+Shift+S`` is always ready.
- Global ``Ctrl+Shift+S`` region capture with a dimmed overlay, live pixel dimensions and a dedicated editor window.
- Annotation: pen, arrow, rectangle, ellipse, highlight, pixel blur, numbered step badges, crop and shaped Arabic/English text, with 40-step undo/redo.
- OCR through Windows.Media.Ocr: every language installed in Windows, auto language selection, 0.37 s for a full Arabic report page on the test machine, copyable OCR boxes.
- Searchable clipboard history and a ``Ctrl+Shift+V`` palette - optionally take over ``Ctrl+V``.
- Image viewer registration, optional Print Screen takeover, optional Ctrl+V clipboard palette, and removal of Windows Snipping Tool / Photos when they are installed (never silently).
- Native Rust + eframe/egui + Win32 GDI. No Electron, no browser runtime, no telemetry.

## Notes

- The build is not code-signed yet, so Windows SmartScreen may warn on first launch. Choose **More info -> Run anyway**, or compare the SHA-256 checksum first.
- Website: https://$($Owner.ToLower()).github.io/$Repo/
- Source, issues and the launch film: https://github.com/$Owner/$Repo

**License:** MIT
"@

$releaseBody = @{ tag_name = $Tag; target_commitish = "main"; name = $ReleaseName; body = $notes; draft = $false; prerelease = $false }
$release = $null
try { $release = Invoke-GH GET "/repos/$Owner/$Repo/releases/tags/$Tag" }
catch { if ((Get-Status $_) -ne 404) { throw } }

if ($null -eq $release) {
    $release = Invoke-GH POST "/repos/$Owner/$Repo/releases" $releaseBody
    Write-Host "Created release $Tag"
} else {
    $release = Invoke-GH PATCH "/repos/$Owner/$Repo/releases/$($release.id)" $releaseBody
    Write-Host "Updated release $Tag"
}

$uploadBase = ($release.upload_url -replace "\{.*\}", "")
foreach ($file in @("LastSnap-Setup-0.1.0.exe", "LastSnap.exe", "SHA256SUMS.txt")) {
    $path = Join-Path $Dist $file
    if (-not (Test-Path $path)) { throw "Missing release asset: $path" }
    $assets = Invoke-GH GET "/repos/$Owner/$Repo/releases/$($release.id)/assets"
    foreach ($a in @($assets)) {
        if ($a -and $a.name -eq $file) {
            Invoke-GH DELETE "/repos/$Owner/$Repo/releases/assets/$($a.id)" | Out-Null
        }
    }
    $uploadUrl = "${uploadBase}?name=$([uri]::EscapeDataString($file))"
    $null = Invoke-RestMethod -Method Post -Uri $uploadUrl -Headers $headers -ContentType "application/octet-stream" -InFile $path -TimeoutSec 300
    Write-Host "Uploaded $file ($([math]::Round((Get-Item $path).Length / 1MB, 2)) MB)"
}

# ----------------------------------------------------------------- pages ----
$pagesUrl = if ($Repo -ieq "$Owner.github.io") { "https://$($Owner.ToLower()).github.io/" } else { "https://$($Owner.ToLower()).github.io/$Repo/" }
if (-not $SkipPages) {
    $pagesBody = @{ source = @{ branch = "main"; path = "/docs" } }
    $hasPages = $true
    try { $null = Invoke-GH GET "/repos/$Owner/$Repo/pages" }
    catch { if ((Get-Status $_) -eq 404) { $hasPages = $false } else { Write-Warning "Pages check failed: $($_.Exception.Message)"; $hasPages = $null } }

    try {
        if ($hasPages -eq $false) {
            $null = Invoke-GH POST "/repos/$Owner/$Repo/pages" $pagesBody
            Write-Host "Enabled GitHub Pages from main:/docs"
        } elseif ($hasPages -eq $true) {
            $null = Invoke-GH PUT "/repos/$Owner/$Repo/pages" $pagesBody
            Write-Host "GitHub Pages already enabled (source ensured: main:/docs)"
        }
        try { $null = Invoke-GH POST "/repos/$Owner/$Repo/pages/builds" @{} } catch {}
    } catch {
        Write-Warning "Could not configure GitHub Pages automatically: $($_.Exception.Message). Enable it in Settings -> Pages: Source 'Deploy from a branch', branch 'main', folder '/docs'."
    }
}

Write-Host ""
Write-Host "Repository: https://github.com/$Owner/$Repo"
Write-Host "Release:    https://github.com/$Owner/$Repo/releases/tag/$Tag"
Write-Host "Website:    $pagesUrl"
Write-Host "Done. Remember to revoke or rotate the token you used."
