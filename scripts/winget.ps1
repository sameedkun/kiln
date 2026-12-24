# Writes Kiln's winget package (sameedkun.Kiln) for a published release: three manifests in
# target\winget\<version>, laid out as microsoft/winget-pkgs wants them.
#
#   powershell -ExecutionPolicy Bypass -File scripts\winget.ps1 -Version 0.1.2
#
# The setup's hash comes from the setup itself, downloaded from the release, and must be what
# the release's .sha256 says. Checked and installed by .github\workflows\winget.yml.
param([Parameter(Mandatory)] [string] $Version)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "not a version: $Version" }
$root = Split-Path -Parent $PSScriptRoot
$id = 'sameedkun.Kiln'
$schema = '1.28.0'
$repo = 'https://github.com/sameedkun/kiln'
$name = "Kiln_${Version}_x64-setup.exe"
$url = "$repo/releases/download/v$Version/$name"

$folder = Join-Path $root "target\winget\$Version"
$manifests = Join-Path $folder "manifests\s\sameedkun\Kiln\$Version"
New-Item -ItemType Directory -Force $manifests | Out-Null

$setup = Join-Path $folder $name
Invoke-WebRequest $url -OutFile $setup -UseBasicParsing
Invoke-WebRequest "$url.sha256" -OutFile "$setup.sha256" -UseBasicParsing
$hash = (Get-FileHash $setup -Algorithm SHA256).Hash
$says = ((Get-Content "$setup.sha256" -Raw).Trim() -split '\s+')[0]
if ($hash -ne $says) { throw "the setup's SHA-256 is $hash, the release says $says" }
# With a token on CI: without one, GitHub's API answers 60 questions an hour per address.
$headers = if ($env:GH_TOKEN) { @{ Authorization = "Bearer $env:GH_TOKEN" } } else { @{} }
$release = Invoke-RestMethod "https://api.github.com/repos/sameedkun/kiln/releases/tags/v$Version" -Headers $headers -UseBasicParsing
$date = ([datetime] $release.published_at).ToUniversalTime().ToString('yyyy-MM-dd')

function Write-Manifest([string] $file, [string] $type, [string] $body) {
    $text = "# yaml-language-server: `$schema=https://aka.ms/winget-manifest.$type.$schema.schema.json`n`n" +
        "PackageIdentifier: $id`nPackageVersion: $Version`n" + $body.Trim().Replace("`r`n", "`n") +
        "`nManifestType: $type`nManifestVersion: $schema`n"
    [IO.File]::WriteAllText((Join-Path $manifests $file), $text, (New-Object Text.UTF8Encoding $false))
}

Write-Manifest "$id.yaml" 'version' 'DefaultLocale: en-US'

# Per user, no administrator (ADR 0093 §2). /P shows the setup's progress and asks nothing.
# On an upgrade, /R opens Kiln again: the setup closes it, and winget has no finish page.
Write-Manifest "$id.installer.yaml" 'installer' @"
InstallerLocale: en-US
InstallerType: nullsoft
Scope: user
MinimumOSVersion: 10.0.17763.0
InstallModes:
- interactive
- silent
- silentWithProgress
InstallerSwitches:
  Silent: /S
  SilentWithProgress: /P
  Upgrade: /UPDATE /R
UpgradeBehavior: install
Commands:
- kiln
ProductCode: Kiln
ReleaseDate: $date
Installers:
- Architecture: x64
  InstallerUrl: $url
  InstallerSha256: $hash
"@

Write-Manifest "$id.locale.en-US.yaml" 'defaultLocale' @"
PackageLocale: en-US
Publisher: Kiln
PublisherUrl: https://github.com/sameedkun
PublisherSupportUrl: $repo/issues
PackageName: Kiln
PackageUrl: $repo
License: Apache-2.0
LicenseUrl: $repo/blob/main/LICENSE
ShortDescription: Local PHP development on Windows, with .test sites, HTTPS, databases and queues.
Description: |-
  Kiln serves your PHP and Laravel projects at https://<project>.test on Windows, without
  Docker or a virtual machine. It installs PHP and Node.js versions side by side, and runs
  MySQL, MariaDB, PostgreSQL, Redis, Mailpit and more, from an app, the tray or the kiln
  command. Every change it makes to Windows is recorded and can be undone.
Moniker: kiln
Tags:
- composer
- laravel
- local-development
- mysql
- php
- web-development
ReleaseNotesUrl: $repo/releases/tag/v$Version
"@

"Wrote $manifests"
"SHA-256 $hash"
