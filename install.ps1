# docatlas installer for Windows (PowerShell 5.1 or newer).
#   irm https://raw.githubusercontent.com/kasaiarashi/docatlas/main/install.ps1 | iex
# Options (environment variables):
#   DOCATLAS_VERSION      version to install, for example 1.0.0 (default: latest)
#   DOCATLAS_INSTALL_DIR  install directory (default: %LOCALAPPDATA%\docatlas\bin)
#   DOCATLAS_NO_PATH      set to 1 to leave the user PATH unchanged

function Install-Docatlas {
    param(
        [string]$Version = $(if ($env:DOCATLAS_VERSION) { $env:DOCATLAS_VERSION } else { 'latest' }),
        [string]$InstallDir = $(if ($env:DOCATLAS_INSTALL_DIR) { $env:DOCATLAS_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'docatlas\bin' }),
        [switch]$NoPath = ($env:DOCATLAS_NO_PATH -eq '1')
    )
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $repo = 'kasaiarashi/docatlas'
    $arch = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
    if ($arch -ne 'AMD64') {
        throw "No release binary for $arch. Build from source: cargo install --git https://github.com/$repo docatlas"
    }
    $target = 'x86_64-pc-windows-msvc'

    if ($Version -eq 'latest') {
        $tag = (Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases/latest" -Headers @{ 'User-Agent' = 'docatlas-installer' }).tag_name
    } else {
        $tag = 'v' + $Version.TrimStart('v')
    }
    if ($tag -notmatch '^v\d') { throw "Cannot find a release tag (got '$tag')." }

    $asset = "docatlas-$tag-$target.zip"
    $base = "https://github.com/$repo/releases/download/$tag"
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("docatlas-install-" + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tmp | Out-Null
    try {
        Write-Host "Installing docatlas $tag ($target)"
        Invoke-WebRequest -Uri "$base/$asset" -OutFile (Join-Path $tmp $asset) -UseBasicParsing
        Invoke-WebRequest -Uri "$base/$asset.sha256" -OutFile (Join-Path $tmp "$asset.sha256") -UseBasicParsing

        $want = ((Get-Content (Join-Path $tmp "$asset.sha256") -Raw).Trim() -split '\s+')[0].ToLower()
        $got = (Get-FileHash (Join-Path $tmp $asset) -Algorithm SHA256).Hash.ToLower()
        if ($want -ne $got) { throw "Checksum mismatch: expected $want, got $got. Nothing was installed." }

        Expand-Archive -Path (Join-Path $tmp $asset) -DestinationPath $tmp -Force
        $src = Join-Path $tmp "docatlas-$tag-$target\docatlas.exe"
        if (-not (Test-Path $src)) { throw 'The archive does not contain docatlas.exe.' }

        New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
        $dest = Join-Path $InstallDir 'docatlas.exe'
        if (Test-Path $dest) {
            # A running copy cannot be overwritten, but it can be renamed.
            Remove-Item "$dest.old" -Force -ErrorAction SilentlyContinue
            Move-Item $dest "$dest.old" -Force
        }
        Copy-Item $src $dest -Force
        Remove-Item "$dest.old" -Force -ErrorAction SilentlyContinue
        Write-Host "Installed: $dest"
        & $dest --version

        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        $onPath = ($userPath -split ';') -contains $InstallDir
        if (-not $onPath -and -not $NoPath) {
            [Environment]::SetEnvironmentVariable('Path', ($userPath.TrimEnd(';') + ';' + $InstallDir).TrimStart(';'), 'User')
            Write-Host "Added $InstallDir to your user PATH. Open a new terminal to use 'docatlas'."
        } elseif (-not $onPath) {
            Write-Host "$InstallDir is not on your PATH."
        }
        Write-Host ''
        Write-Host "Next: run 'docatlas init' in a project to register the MCP server."
        Write-Host 'Update later with: docatlas update'
    } finally {
        Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
    }
}

Install-Docatlas
