# Installs xagy on Windows.
#   .\install.ps1              from a clone: builds it
#   irm https://raw.githubusercontent.com/Auvryy/xagy/main/install.ps1 | iex
# Set $env:XAGY_BIN_DIR to install somewhere else.

function Install-Xagy {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    $repo = 'Auvryy/xagy'
    $binDir = if ($env:XAGY_BIN_DIR) { $env:XAGY_BIN_DIR } else { Join-Path $env:LOCALAPPDATA 'Programs\xagy' }
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("xagy-" + [Guid]::NewGuid())
    New-Item -ItemType Directory -Path $tmp | Out-Null

    function Build($dir) {
        $cargo = (Get-Command cargo -ErrorAction SilentlyContinue).Source
        if (-not $cargo) {
            $candidate = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
            if (Test-Path $candidate) { $cargo = $candidate }
        }
        if (-not $cargo) {
            throw "Building xagy needs Rust. Install it from https://rustup.rs, open a new terminal and run this again."
        }
        Write-Host 'Building xagy. This takes a few minutes.'
        & $cargo build --release --locked --manifest-path (Join-Path $dir 'Cargo.toml') --target-dir (Join-Path $dir 'target')
        if ($LASTEXITCODE -ne 0) { throw 'The build failed. See the messages above.' }
        Join-Path $dir 'target\release\xagy.exe'
    }

    try {
        if ($PSScriptRoot -and (Test-Path (Join-Path $PSScriptRoot 'Cargo.toml'))) {
            $exe = Build $PSScriptRoot | Select-Object -Last 1
        } else {
            $zip = Join-Path $tmp 'xagy.zip'
            $url = "https://github.com/$repo/releases/latest/download/xagy-windows-x86_64.zip"
            $found = $true
            try { Invoke-WebRequest -UseBasicParsing $url -OutFile $zip } catch { $found = $false }
            if ($found) {
                Invoke-WebRequest -UseBasicParsing "$url.sha256" -OutFile "$zip.sha256"
                $want = ((Get-Content "$zip.sha256" -Raw).Trim() -split '\s+')[0]
                if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $want) {
                    throw 'The download is damaged. Nothing was installed.'
                }
                Expand-Archive $zip -DestinationPath $tmp
                $exe = Join-Path $tmp 'xagy.exe'
            } else {
                Write-Host 'There is no ready-made xagy to download, so it has to be built.'
                if (-not (Get-Command git -ErrorAction SilentlyContinue)) { throw 'Install git, then run this again.' }
                git clone --depth 1 "https://github.com/$repo" (Join-Path $tmp 'src')
                if ($LASTEXITCODE -ne 0) { throw 'Could not download the source.' }
                $exe = Build (Join-Path $tmp 'src') | Select-Object -Last 1
            }
        }
        New-Item -ItemType Directory -Force -Path $binDir | Out-Null
        try {
            Copy-Item $exe (Join-Path $binDir 'xagy.exe') -Force
        } catch {
            throw "Could not replace xagy.exe. Close every running xagy and run this again."
        }
    } finally {
        Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
    }

    Write-Host ''
    Write-Host "Installed $(& (Join-Path $binDir 'xagy.exe') --version) in $binDir"
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (($env:Path -split ';') -notcontains $binDir) {
        if (($userPath -split ';') -notcontains $binDir) {
            $newPath = if ($userPath) { $userPath.TrimEnd(';') + ';' + $binDir } else { $binDir }
            [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
            Write-Host 'Added it to your PATH. Other open terminals need a restart.'
        }
        $env:Path += ";$binDir"
    }
    if (-not (Get-Command agy -ErrorAction SilentlyContinue) -and -not (Test-Path (Join-Path $env:LOCALAPPDATA 'agy\bin\agy.exe'))) {
        Write-Host ''
        Write-Host 'xagy needs agy, which is not installed yet:'
        Write-Host '  irm https://antigravity.google/cli/install.ps1 | iex'
    }
    Write-Host ''
    Write-Host 'Start it with: xagy'
}

Install-Xagy
