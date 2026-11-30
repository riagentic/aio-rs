# Installs aio-rs @VERSION@ (the `ax` command), prebuilt: made by
# `ax release --aio`, which pinned each build's SHA-256 here. Nothing
# runs before its checksum matches.
#   powershell -ExecutionPolicy Bypass -File install.ps1   (beside the release's files: offline)
#   irm <url>/install.ps1 | iex                            (aio's one line)
#   $env:AIO_DOWNLOAD = '<url>' first for another url, or a folder holding the release's files
# ax goes where cargo puts what it installs ($env:CARGO_HOME\bin), with Rust
# installed there first when it isn't (rustup-init, as https://rustup.rs
# does: for this user, no administrator), then `ax setup` checks and fetches
# what making apps needs, naming the C++ build tools if they are missing. A failure throws:
# under iex the window stays open, under -File the exit code is 1.
function Install-Ax {
  $ErrorActionPreference = 'Stop'
  $version = '@VERSION@'
  $pins = @{
@PINS@
  }
  $here = $PSScriptRoot
  $base = if ($env:AIO_DOWNLOAD) { $env:AIO_DOWNLOAD } elseif ('@URL@') { '@URL@' } else { $here }
  $sourceBuild = "from source instead (minutes): cargo install --locked --git https://github.com/riagentic/aio-rs --tag v$version aio-rs-cli"
  $triple = if ($env:PROCESSOR_ARCHITECTURE -eq 'AMD64') { 'x86_64-pc-windows-gnu' } else { $env:PROCESSOR_ARCHITECTURE }
  $want = $pins[$triple]
  if (-not $want) { throw "ax: no prebuilt aio-rs $version for Windows $triple; $sourceBuild" }
  $cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
  $bin = Join-Path $cargo 'bin'
  $rustupFix = 'install Rust (winget install Rustlang.Rustup), then run this again'
  if (-not (Test-Path $bin)) {
    Write-Host 'ax: installing Rust, which every app builds with (rustup, for this user; no administrator)...'
    $init = Join-Path ([IO.Path]::GetTempPath()) ("rustup-init-" + [Guid]::NewGuid() + ".exe")
    try {
      Invoke-WebRequest -UseBasicParsing -Uri 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe' -OutFile $init
      & $init -y --profile minimal
      if ($LASTEXITCODE -ne 0) { throw "it exited with $LASTEXITCODE" }
    } catch {
      throw "ax: Rust's installer failed ($($_.Exception.Message)); $rustupFix"
    } finally {
      Remove-Item -Force $init -ErrorAction SilentlyContinue
    }
    if (-not (Test-Path $bin)) { throw "ax: Rust's installer made no ${bin}; $rustupFix" }
  }
  # This run finds what it installed (a new terminal does: rustup sets the user's PATH).
  $env:PATH = "$bin;$env:PATH"
  $file = "aio-rs-$version-$triple.zip"
  # Run beside the release's files, it takes them (the pinned url is for a download).
  if (-not $env:AIO_DOWNLOAD -and $here -and (Test-Path (Join-Path $here $file))) { $base = $here }
  $tmp = Join-Path ([IO.Path]::GetTempPath()) ("ax-install-" + [Guid]::NewGuid())
  New-Item -ItemType Directory $tmp | Out-Null
  try {
    try {
      if ($base -match '^(https?|file)://') {
        Invoke-WebRequest -UseBasicParsing -Uri "$base/$file" -OutFile "$tmp\$file"
      } else {
        Copy-Item (Join-Path $base $file) "$tmp\$file"
      }
    } catch {
      throw "ax: could not get $base/${file}: $($_.Exception.Message); $sourceBuild"
    }
    $got = (Get-FileHash -Algorithm SHA256 "$tmp\$file").Hash.ToLower()
    if ($got -ne $want) { throw "ax: $file has SHA-256 $got, expected ${want}: not installed" }
    Expand-Archive "$tmp\$file" -DestinationPath "$tmp\x"
    # A running ax.exe (ax dev in another window) can't be overwritten, only
    # renamed: the new one is copied beside it, the old moved aside, the new
    # renamed in (the old put back if that fails).
    $exe = Join-Path $bin 'ax.exe'
    $new = "$exe.new"
    $old = Join-Path $bin 'ax.old.exe'
    Copy-Item -Force "$tmp\x\ax.exe" $new
    Remove-Item -Force $old -ErrorAction SilentlyContinue
    if (Test-Path $old) { $old = Join-Path $bin ("ax.old-" + [Guid]::NewGuid() + ".exe") }
    if (Test-Path $exe) { Move-Item $exe $old }
    try { Move-Item $new $exe } catch { if (Test-Path $old) { Move-Item $old $exe }; Remove-Item -Force $new; throw }
    # Gone at once unless it still runs (then the next install or ax upgrade takes it).
    Remove-Item -Force $old -ErrorAction SilentlyContinue
  } finally {
    Remove-Item -Recurse -Force $tmp
  }
  Write-Host "aio-rs $version installed: $bin\ax.exe"
  & (Join-Path $bin 'ax.exe') setup
  if ($LASTEXITCODE -ne 0) { throw "ax is installed; ax setup says above what is still missing" }
}

Install-Ax
