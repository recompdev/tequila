<#
.SYNOPSIS
Builds and packages the portable Windows x64 release (tequila.exe, tequila-launcher.exe and the
native version's own files in native\).
.DESCRIPTION
Both programs are built from the current checkout with a fresh build ID (commit + time) that is
compiled into them (apps/larp/build.rs, launcher/src-tauri/build.rs). Before and after zipping,
the script checks that both executables carry that ID, so an executable left over from an
earlier build or another target folder can never be packaged. It also refuses a dirty checkout
or versions that disagree between the launcher manifests and CHANGELOG.md.
.PARAMETER TargetDir
Cargo output directory. Defaults to CARGO_TARGET_DIR, then the checkout's target directory.
The launcher is built into <TargetDir>\launcher.
The native version (native/, a workspace of its own) is built into <TargetDir>\native.
.PARAMETER D3D12Core
Microsoft's D3D12Core.dll of the Agility SDK 1.620.2, with its LICENSE.txt beside it. It goes into
native\D3D12 of the package, where the game's program looks for it. Defaults to
TEQUILA_D3D12CORE, then D3D12\D3D12Core.dll in the checkout. Never downloaded here: the launcher's
Runtimes page or scripts\get-runtimes.ps1 installs one.
.PARAMETER Lto
How the programs are linked: fat, as every published build is, or thin, which takes minutes instead of
the better part of an hour and is for trying the package only. The closing line names it.
.PARAMETER PipelineList
A list of the engine's pipelines for tequila.exe to carry (apps/larp/src/native/list.rs), made with
"tequila pipeline-list --carry <file> <render.pipelines>". With it a player's first native session has
them compiled before play; without it only those that need no list, and the first session stutters. It
holds hashes of the game's programs and states, none of the programs. Defaults to TEQUILA_NATIVE_LIST.
.PARAMETER BuildId
Explicit build ID (<commit12>-<yyyyMMddHHmmss>) to stamp in build mode or require in -SkipBuild mode.
When omitted, build mode generates a fresh UTC timestamp and -SkipBuild accepts any ID matching HEAD.
.PARAMETER SkipBuild
Packages existing builds. All must carry a build ID of the current commit, from the same run
of this script.
.PARAMETER SkipInstaller
Builds only the portable package and removes any previous installer from dist.
.PARAMETER AllowDirty
Packages a checkout with uncommitted changes, including untracked files (test builds only).
.EXAMPLE
.\scripts\build-release.ps1 -TargetDir F:\DevCaches\tequila-fat
#>
[CmdletBinding()]
param(
    [string]$TargetDir = $env:CARGO_TARGET_DIR,
    [string]$D3D12Core = $env:TEQUILA_D3D12CORE,
    [ValidateSet('fat', 'thin')][string]$Lto = 'fat',
    [string]$PipelineList = $env:TEQUILA_NATIVE_LIST,
    [string]$BuildId = '',
    [switch]$SkipBuild,
    [switch]$SkipInstaller,
    [switch]$AllowDirty,
    [switch]$Help
)

$ErrorActionPreference = 'Stop'
if ($Help) {
    Get-Help $PSCommandPath -Detailed
    return
}

function Find-Dxc {
    if ($env:DXC) {
        $command = Get-Command -Name $env:DXC -CommandType Application -ErrorAction SilentlyContinue |
            Select-Object -First 1
        if (-not $command) { throw "DXC points to '$env:DXC', which could not be found." }
        return $command.Source
    }

    $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    foreach ($root in @($kits, 'C:\VulkanSDK')) {
        $relativeDxc = if ($root -eq $kits) { 'x64\dxc.exe' } else { 'Bin\dxc.exe' }
        $versions = Get-ChildItem -LiteralPath $root -Directory -ErrorAction SilentlyContinue |
            Where-Object Name -Match '^\d+\.\d+(\.\d+){0,2}$' |
            Sort-Object { [version]$_.Name } -Descending
        foreach ($version in $versions) {
            $candidate = Join-Path $version.FullName $relativeDxc
            if (Test-Path -LiteralPath $candidate -PathType Leaf) { return $candidate }
        }
    }

    $command = Get-Command -Name dxc.exe -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1
    if ($command) { return $command.Source }
    throw 'DXC could not be found. Install the Windows or Vulkan SDK, or set DXC to dxc.exe.'
}

function Find-Makensis {
    if ($env:MAKENSIS) {
        $command = Get-Command -Name $env:MAKENSIS -CommandType Application -ErrorAction SilentlyContinue |
            Select-Object -First 1
        if (-not $command) { throw "MAKENSIS points to '$env:MAKENSIS', which could not be found." }
        return $command.Source
    }
    $command = Get-Command -Name makensis.exe -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1
    if ($command) { return $command.Source }
    foreach ($candidate in @(
        (Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe'),
        (Join-Path $env:ProgramFiles 'NSIS\makensis.exe')
    )) {
        if ($candidate -and (Test-Path -LiteralPath $candidate -PathType Leaf)) { return $candidate }
    }
    throw 'NSIS makensis.exe could not be found. Install NSIS, set MAKENSIS, or pass -SkipInstaller.'
}

# The build IDs (`TEQUILA-BUILD-ID:<commit12>-<yyyyMMddHHmmss>;`) found in an executable's bytes.
function Get-BuildIds([byte[]]$Bytes) {
    $text = [Text.Encoding]::GetEncoding(28591).GetString($Bytes)
    @([regex]::Matches($text, 'TEQUILA-BUILD-ID:([0-9a-f]{12}-[0-9]{14});') | ForEach-Object { $_.Groups[1].Value } |
        Select-Object -Unique)
}

# Throws unless the executable carries exactly the expected build ID.
function Assert-BuildId([string]$Name, [byte[]]$Bytes, [string]$Expected) {
    $ids = @(Get-BuildIds $Bytes)
    if ($ids.Count -ne 1 -or $ids[0] -ne $Expected) {
        $found = if ($ids.Count) { $ids -join ', ' } else { 'none (a build made outside this script)' }
        throw "$Name has build ID $found, expected $Expected. Refusing to package a stale or foreign build."
    }
}

# Read only the launcher's [package] or [[package]] table, never a dependency's version.
function Get-LauncherVersion([string]$Path) {
    $packages = @((Get-Content -LiteralPath $Path -Raw) -csplit '(?m)^(?=\[)' |
        Where-Object { $_ -cmatch '^(?:\[package\]|\[\[package\]\])\s' -and $_ -cmatch '(?m)^name\s*=\s*"tequila-launcher"\s*$' })
    if ($packages.Count -ne 1 -or $packages[0] -cnotmatch '(?m)^version\s*=\s*"([^"]+)"\s*$') {
        throw "Expected one tequila-launcher package with a version in '$Path'."
    }
    $Matches[1]
}

# Runs a native command in a folder with extra environment variables, restoring them after.
function Invoke-Build([string]$Dir, [hashtable]$Env, [scriptblock]$Command) {
    $previous = @{}
    foreach ($name in $Env.Keys) {
        $previous[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
        [Environment]::SetEnvironmentVariable($name, $Env[$name], 'Process')
    }
    Push-Location -LiteralPath $Dir
    # cargo and pnpm report progress on stderr; with output redirected, Windows PowerShell
    # turns each line into an error record, so failure is judged by the exit code alone.
    $ErrorActionPreference = 'Continue'
    try {
        & $Command
        if ($LASTEXITCODE -ne 0) { throw "Build step in '$Dir' failed with exit code $LASTEXITCODE." }
    } finally {
        Pop-Location
        foreach ($name in $previous.Keys) {
            if ($null -eq $previous[$name]) {
                Remove-Item -LiteralPath "Env:$name" -ErrorAction SilentlyContinue
            } else {
                [Environment]::SetEnvironmentVariable($name, $previous[$name], 'Process')
            }
        }
    }
}

# The compiler writes the source path of every panic into the program, and with it the name of the
# Windows account of whoever builds (Cargo's and rustup's folders are below it). They are shortened.
# Joined by 0x1F, as CARGO_ENCODED_RUSTFLAGS wants it: a path may hold spaces.
function Join-RustFlags([string]$Repo, [string[]]$Flags) {
    $user = [Environment]::GetFolderPath('UserProfile')
    $cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $user '.cargo' }
    $rustup = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $user '.rustup' }
    # (of several that fit, the compiler takes the last)
    $remap = "--remap-path-prefix=$user=~", "--remap-path-prefix=$Repo=tequila",
        "--remap-path-prefix=$rustup=rustup", "--remap-path-prefix=$cargo=cargo"
    (@($Flags) + $remap | Where-Object { $_ }) -join [string][char]0x1F
}

# The same for the C sources (libopus names its file in every check): MSVC takes the checkout off
# the front of __FILE__. Quoted, and read so by the cc crate with CC_SHELL_ESCAPED_FLAGS, for a
# path with spaces.
$plainPaths = @{ CC_SHELL_ESCAPED_FLAGS = '1'; CFLAGS = "'/d1trimfile:$((Get-Item -LiteralPath (Join-Path $PSScriptRoot '..')).FullName)\'" }

$repo = (Get-Item -LiteralPath (Join-Path $PSScriptRoot '..')).FullName
if (-not $TargetDir) { $TargetDir = Join-Path $repo 'target' }
$TargetDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($TargetDir)
$launcherTargetDir = Join-Path $TargetDir 'launcher'
$targetTriple = 'x86_64-pc-windows-msvc'
$launcherDir = Join-Path $repo 'launcher'

# The commit being released, and a clean checkout so the build matches it.
$commit = (& git -C $repo rev-parse HEAD).Trim()
if ($LASTEXITCODE -ne 0 -or $commit -notmatch '^[0-9a-f]{40}$') { throw 'Could not read the checkout commit.' }
if (-not $AllowDirty) {
    $status = & git -C $repo status --porcelain=v1 --untracked-files=all
    if ($LASTEXITCODE -ne 0) { throw 'Could not check the checkout for uncommitted changes.' }
    # Only the seven untracked local icon drafts are exempt. Tracked changes still count.
    $dirty = $status | Where-Object { $_ -cnotmatch '^\?\? launcher/src-tauri/icons/icon-[1-7]\.png$' }
    if ($dirty) {
        throw "The checkout has uncommitted changes:`n$($dirty -join "`n")`nCommit them or pass -AllowDirty."
    }
}

# One version everywhere: the launcher reads its own to offer updates.
$version = Get-LauncherVersion (Join-Path $launcherDir 'src-tauri\Cargo.toml')
$versions = [ordered]@{
    'launcher/src-tauri/Cargo.toml' = $version
    'launcher/src-tauri/Cargo.lock' = Get-LauncherVersion (Join-Path $launcherDir 'src-tauri\Cargo.lock')
    'launcher/src-tauri/tauri.conf.json' = (Get-Content -Raw (Join-Path $launcherDir 'src-tauri\tauri.conf.json') | ConvertFrom-Json).version
    'launcher/package.json' = (Get-Content -Raw (Join-Path $launcherDir 'package.json') | ConvertFrom-Json).version
    # (What F1 and the performance overlay of the native version show.)
    'native/crates/tequila-overlay/Cargo.toml' = ([regex]::Match((Get-Content -Raw (Join-Path $repo 'native\crates\tequila-overlay\Cargo.toml')), '(?m)^version\s*=\s*"([^"]+)"')).Groups[1].Value
    'Cargo.toml' = ([regex]::Match((Get-Content -Raw (Join-Path $repo 'Cargo.toml')), '(?m)^version\s*=\s*"([^"]+)"')).Groups[1].Value
    'CHANGELOG.md' = ([regex]::Match((Get-Content -Raw (Join-Path $repo 'CHANGELOG.md')), '(?m)^## v?(\d\S*)')).Groups[1].Value
}
$mismatches = @($versions.Values | Where-Object { $_ -isnot [string] -or $_ -cne $version })
# (a test build carries a suffix: 0.6.0-test.1 is offered 0.6.0 later, and never an older release)
if ($version -notmatch '^\d+\.\d+\.\d+(-[0-9a-z]+(\.[0-9a-z]+)*)?$' -or $mismatches.Count) {
    throw "Versions disagree: $(($versions.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join ', ')."
}

$exe = Join-Path $TargetDir "$targetTriple\release\tequila.exe"
$launcherExe = Join-Path $launcherTargetDir 'release\tequila-launcher.exe'

# The native version: the library the game's program begins in, the tool that makes that program on
# the player's PC, and Microsoft's Direct3D runtime. Nothing made from the game (render.pack,
# native\tequila.exe) is ever packaged. The launcher's updater takes exactly these three
# (launcher/src-tauri/src/native.rs, SHIPPED).
$nativeTargetDir = Join-Path $TargetDir 'native'
$nativeOutput = Join-Path $nativeTargetDir "$targetTriple\release"
$nativeBuilt = @('tequila_native.dll', 'tequila-native.exe')
if (-not $D3D12Core) { $D3D12Core = Join-Path $repo 'D3D12\D3D12Core.dll' }
$D3D12Core = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($D3D12Core)
$d3d12License = Join-Path (Split-Path -Parent $D3D12Core) 'LICENSE.txt'
foreach ($path in @($D3D12Core, $d3d12License)) {
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "Missing '$path'. Pass -D3D12Core with the D3D12Core.dll of the Agility SDK 1.620.2, its LICENSE.txt beside it."
    }
}
# (the same file the launcher installs: launcher/src-tauri/src/runtimes.rs)
if ((Get-FileHash -LiteralPath $D3D12Core -Algorithm SHA256).Hash -ne '70A6D47D335B4A15180544C01A35B84474522A369DC582D85FE057313A3AEAA0') {
    throw "'$D3D12Core' is not the D3D12Core.dll of the Agility SDK 1.620.2, which the native version asks Windows for."
}
if ($PipelineList) {
    $PipelineList = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($PipelineList)
    if (-not (Test-Path -LiteralPath $PipelineList -PathType Leaf)) { throw "Missing '$PipelineList' (-PipelineList)." }
}
$nativeFiles = [ordered]@{
    'native/tequila_native.dll' = Join-Path $nativeOutput 'tequila_native.dll'
    'native/tequila-native.exe' = Join-Path $nativeOutput 'tequila-native.exe'
    'native/D3D12/D3D12Core.dll' = $D3D12Core
}

if ($BuildId -and ($BuildId -notmatch '^[0-9a-f]{12}-[0-9]{14}$' -or -not $BuildId.StartsWith($commit.Substring(0, 12) + '-'))) {
    throw "BuildId '$BuildId' must match '$($commit.Substring(0, 12))-<yyyyMMddHHmmss>'."
}

if ($SkipBuild) {
    foreach ($path in @($exe, $launcherExe) + @($nativeFiles.Values)) {
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
            throw "Release executable missing at '$path'. Run the script without -SkipBuild first."
        }
    }
    $ids = @(Get-BuildIds ([IO.File]::ReadAllBytes($exe)))
    if ($ids.Count -ne 1 -or -not $ids[0].StartsWith($commit.Substring(0, 12) + '-')) {
        throw "'$exe' was not built by this script from commit $($commit.Substring(0, 12)). Run without -SkipBuild."
    }
    if ($BuildId -and $ids[0] -ne $BuildId) {
        throw "'$exe' has build ID $($ids[0]), expected $BuildId. Refusing to package a stale or foreign build."
    }
    $buildId = $ids[0]
} else {
    $buildId = if ($BuildId) { $BuildId } else { $commit.Substring(0, 12) + '-' + (Get-Date).ToUniversalTime().ToString('yyyyMMddHHmmss') }
    $dxc = Find-Dxc
    & $dxc -help | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "DXC failed to start at '$dxc'." }

    # pnpm builds the launcher's web UI: check for it (or corepack's) before the long fat-LTO
    # build rather than failing after it (#128).
    $pnpm = @(if (Get-Command pnpm.cmd -ErrorAction SilentlyContinue) {
        'pnpm.cmd'
    } elseif (Get-Command pnpm -ErrorAction SilentlyContinue) {
        'pnpm'
    } elseif (Get-Command corepack -ErrorAction SilentlyContinue) {
        'corepack', 'pnpm'
    } else {
        throw "pnpm not found on PATH, and corepack is unavailable. Install pnpm or run 'corepack enable' before building a release."
    })
    $pnpmArgs = @($pnpm | Select-Object -Skip 1)
    # (judged by the exit code alone, as Invoke-Build does: corepack's pnpm writes a download
    # notice to stderr on first use)
    $preference = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        & $pnpm[0] @pnpmArgs --version | Out-Null
    } finally {
        $ErrorActionPreference = $preference
    }
    if ($LASTEXITCODE -ne 0) { throw "pnpm failed to start ('$($pnpm -join ' ') --version')." }

    # Fail on dependency or UI errors before spending minutes linking the runtime.
    Invoke-Build $launcherDir @{ COREPACK_ENABLE_AUTO_PIN = '0' } { & $pnpm[0] @pnpmArgs install --frozen-lockfile --config.strict-dep-builds=false }
    Invoke-Build $launcherDir @{ COREPACK_ENABLE_AUTO_PIN = '0' } { & $pnpm[0] @pnpmArgs run build }

    # The native version first: tequila.exe carries its two files too (apps/larp/build.rs), for
    # players who get tequila.exe alone and for launchers whose updater does not know native\ yet.
    # Library and tool one after the other: at once they write over each other's files.
    $nativeEnv = @{
        DXC = $dxc
        RUSTFLAGS = $null
        CARGO_ENCODED_RUSTFLAGS = Join-RustFlags $repo @('-C', 'target-cpu=x86-64-v3')
        CARGO_TARGET_DIR = $nativeTargetDir
        CARGO_PROFILE_RELEASE_LTO = $Lto
        TEQUILA_BUILD_ID = $buildId
    } + $plainPaths
    # One codegen unit with fat LTO, as tequila.exe has below.
    if ($Lto -eq 'fat') { $nativeEnv.CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1' }
    Invoke-Build (Join-Path $repo 'native') $nativeEnv { cargo build --release --locked -p tequila-game --lib --target $targetTriple }
    Invoke-Build (Join-Path $repo 'native') $nativeEnv { cargo build --release --locked -p tequila-game --bin tequila-native --target $targetTriple }
    foreach ($name in $nativeBuilt) {
        if (-not (Test-Path -LiteralPath (Join-Path $nativeOutput $name) -PathType Leaf)) {
            throw "The native build made no $name in '$nativeOutput'."
        }
    }

    # tequila.exe: fat LTO and one codegen unit, as the published builds are (-Lto thin: a test's). native-pack: it can make
    # the native version's render.pack from the player's game.
    Invoke-Build $repo ($plainPaths + @{
        TEQUILA_NATIVE_DIR = $nativeOutput
        TEQUILA_NATIVE_LIST = $PipelineList
        TEQUILA_NATIVE_D3D12 = $D3D12Core
        DXC = $dxc
        RUSTFLAGS = $null
        CARGO_ENCODED_RUSTFLAGS = Join-RustFlags $repo @('-C', 'target-cpu=x86-64-v3')
        CARGO_TARGET_DIR = $TargetDir
        CARGO_PROFILE_RELEASE_LTO = $Lto
        CARGO_PROFILE_RELEASE_CODEGEN_UNITS = if ($Lto -eq 'fat') { '1' } else { '16' }
        TEQUILA_BUILD_ID = $buildId
    }) { cargo build --release --locked -p larp --features native-pack --target $targetTriple }

    # Embed the web UI built above.
    $launcherEnv = @{
        RUSTFLAGS = $null
        CARGO_ENCODED_RUSTFLAGS = Join-RustFlags $repo @()
        CARGO_TARGET_DIR = $launcherTargetDir
        TEQUILA_BUILD_ID = $buildId
    }
    if ($env:TEQUILA_DISCORD_APP_ID) { $launcherEnv['TEQUILA_DISCORD_APP_ID'] = $env:TEQUILA_DISCORD_APP_ID }
    if ($env:TEQUILA_DISCORD_CONFIG_URL) { $launcherEnv['TEQUILA_DISCORD_CONFIG_URL'] = $env:TEQUILA_DISCORD_CONFIG_URL }
    Invoke-Build (Join-Path $launcherDir 'src-tauri') $launcherEnv { cargo build --release --locked }
}

Assert-BuildId 'tequila.exe' ([IO.File]::ReadAllBytes($exe)) $buildId
Assert-BuildId 'tequila-launcher.exe' ([IO.File]::ReadAllBytes($launcherExe)) $buildId
# (The native library holds the ID as plain text, for its log.)
$text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($nativeFiles['native/tequila_native.dll']))
if ($text.IndexOf($buildId, [StringComparison]::Ordinal) -lt 0) {
    throw "tequila_native.dll is not of build $buildId. Refusing to package a stale or foreign build."
}
$profileName = Split-Path -Leaf ([Environment]::GetFolderPath('UserProfile'))
foreach ($path in @($exe, $launcherExe) + @($nativeBuilt | ForEach-Object { Join-Path $nativeOutput $_ })) {
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($path))
    if ($text.IndexOf("\Users\$profileName\", [StringComparison]::OrdinalIgnoreCase) -ge 0) {
        Write-Warning "'$path' still holds a path below this Windows account's folder."
    }
}

# build.rs writes shader output below the checkout, independent of CARGO_TARGET_DIR.
$shaderSource = Join-Path $repo 'shaders\replace'
$shaderOutput = Join-Path $repo 'target\shader-replace'
# Exclude shaders listed in RETIRED (crates/larp-gpu/src/retired_shaders.rs) so clean installs
# do not ship unused graphics-stage replacements or log "is retired" lines on boot (#227).
$shaderReplaceRs = Get-Content -Raw (Join-Path $repo 'crates\larp-gpu\src\retired_shaders.rs')
# Fail closed if the Rust format changes, even if some entries still look valid.
$retiredBlocks = [regex]::Matches(($shaderReplaceRs -replace '(?m)//.*$', ''),
    '(?ms)^[ \t]*const RETIRED:\s*&\[&str\]\s*=\s*&\[(.*?)\];')
if ($retiredBlocks.Count -ne 1) { throw 'Expected one RETIRED shader list in retired_shaders.rs.' }
$retiredBlock = $retiredBlocks[0].Groups[1].Value.Trim() -replace ',$', ''
$retiredShaders = foreach ($entry in $retiredBlock.Split(',')) {
    if ($entry.Trim() -cnotmatch '^"([0-9a-f]{16}\.(?:compute|pixel|vertex|mesh))"$') {
        throw "Invalid or empty RETIRED shader entry in retired_shaders.rs: '$entry'."
    }
    $Matches[1]
}
$latestInclude = Get-ChildItem -LiteralPath (Join-Path $repo 'shaders') -File -Recurse |
    Where-Object Extension -In '.hlsli', '.h' |
    Sort-Object LastWriteTimeUtc -Descending |
    Select-Object -First 1
$sources = @(Get-ChildItem -LiteralPath $shaderSource -File |
    Where-Object Extension -In '.hlsl', '.views', '.interface', '.cbvs', '.srvs', '.tsrvs', '.tuavs' |
    Where-Object {
        $stem = [IO.Path]::GetFileNameWithoutExtension($_.Name).ToLowerInvariant()
        $retiredShaders -notcontains $stem
    })
if (-not ($sources | Where-Object Extension -EQ '.hlsl')) { throw 'No replacement shader sources found.' }

# Use the same relative names as the launcher, including the separate -Od
# variant produced by apps/larp/build.rs for affected NVIDIA drivers.
$shadowVariant = 'nvidia-od/191ecaed66eea3b1.compute.dxil'
# Opt-in variants (apps/larp/build.rs VARIANTS): a source naming the define is
# also built with it set into <folder>/. The loader reads them only while the
# matching LARP_* switch is on.
$variantDirs = [ordered]@{}
# Raw shadow programs (apps/larp/build.rs raw_set): shaders/replace/raw/*.compute.hlsl
# into raw/. The loader reads them only while LARP_RAW_SHADOWS is set.
$rawSources = @(Get-ChildItem -LiteralPath (Join-Path $shaderSource 'raw') -File -Filter '*.compute.hlsl' -ErrorAction SilentlyContinue)
$extraDirs = @($variantDirs.Keys) + 'raw'
$shaderFiles = [ordered]@{}
foreach ($source in $sources) {
    $name = if ($source.Extension -eq '.hlsl') {
        [IO.Path]::ChangeExtension($source.Name, '.dxil')
    } else {
        $source.Name
    }
    $path = Join-Path $shaderOutput $name
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing shader output '$path'." }
    $output = Get-Item -LiteralPath $path
    if ($source.Extension -eq '.hlsl') {
        if ($output.Length -lt 32 -or $output.LastWriteTimeUtc -lt $source.LastWriteTimeUtc -or
            ($latestInclude -and $output.LastWriteTimeUtc -lt $latestInclude.LastWriteTimeUtc)) {
            throw "Shader output '$path' is incomplete or stale. Rebuild before packaging."
        }
    } elseif ((Get-FileHash -LiteralPath $path).Hash -ne (Get-FileHash -LiteralPath $source.FullName).Hash) {
        throw "Shader metadata '$path' differs from its source. Rebuild before packaging."
    }
    $shaderFiles[$name] = $output
    if ("nvidia-od/$name" -eq $shadowVariant) {
        $variant = Get-Item -LiteralPath (Join-Path $shaderOutput $shadowVariant)
        if ($variant.Length -lt 32 -or $variant.LastWriteTimeUtc -lt $source.LastWriteTimeUtc -or
            ($latestInclude -and $variant.LastWriteTimeUtc -lt $latestInclude.LastWriteTimeUtc)) {
            throw "Shader output '$variant' is incomplete or stale. Rebuild before packaging."
        }
        $shaderFiles[$shadowVariant] = $variant
    }
    if ($source.Extension -eq '.hlsl') {
        $text = [IO.File]::ReadAllText($source.FullName)
        foreach ($sub in $variantDirs.Keys) {
            if (-not $text.Contains($variantDirs[$sub])) { continue }
            $variantPath = Join-Path $shaderOutput "$sub\$name"
            if (-not (Test-Path -LiteralPath $variantPath -PathType Leaf)) { throw "Missing shader output '$variantPath'." }
            $variant = Get-Item -LiteralPath $variantPath
            if ($variant.Length -lt 32 -or $variant.LastWriteTimeUtc -lt $source.LastWriteTimeUtc -or
                ($latestInclude -and $variant.LastWriteTimeUtc -lt $latestInclude.LastWriteTimeUtc)) {
                throw "Shader output '$variantPath' is incomplete or stale. Rebuild before packaging."
            }
            $shaderFiles["$sub/$name"] = $variant
        }
    }
}
foreach ($source in $rawSources) {
    $name = [IO.Path]::ChangeExtension($source.Name, '.dxil')
    $rawPath = Join-Path $shaderOutput "raw\$name"
    if (-not (Test-Path -LiteralPath $rawPath -PathType Leaf)) { throw "Missing shader output '$rawPath'." }
    $raw = Get-Item -LiteralPath $rawPath
    if ($raw.Length -lt 32 -or $raw.LastWriteTimeUtc -lt $source.LastWriteTimeUtc -or
        ($latestInclude -and $raw.LastWriteTimeUtc -lt $latestInclude.LastWriteTimeUtc)) {
        throw "Shader output '$rawPath' is incomplete or stale. Rebuild before packaging."
    }
    # 0.5.1: built into tequila.exe (apps/larp/build.rs built_in_raw), not shipped as files: the
    # 0.4.3 updater refuses any shader-replace/raw/ entry and so the whole update. Still checked
    # fresh above, as tequila.exe embeds these outputs.
}

$package = 'tequila-win64'
$zipName = "$package.zip"
$setupName = 'TEQUILA-Setup.exe'
$dist = Join-Path $repo 'dist'
$release = Join-Path $dist $package
$stage = Join-Path $dist ('.release-' + [guid]::NewGuid().ToString('N') + '.part')
$payload = Join-Path $stage $package
$backup = Join-Path $stage 'previous'
$makensis = if (-not $SkipInstaller) { Find-Makensis } else { $null }

$rootFiles = @('tequila.exe', 'tequila-launcher.exe', 'LICENSE', 'ATTRIBUTION.md', 'README.md', 'CHANGELOG.md')
$subfolders = @{
    'scripts' = '^get-runtimes\.ps1$'
    'licenses' = '^(D3D12MA-(LICENSE|NOTICES)|VI-Ultrawide-CREDITS|Save-Garage-NOTICE|(D3D12|libdeflate|opus|RenoDX|faster-startup)-LICENSE)\.txt$'
    'native' = '^(tequila_native\.dll|tequila-native\.exe)$'
    'shader-replace' = '^[0-9a-f]{16}\.(compute|pixel|vertex|mesh)\.(dxil|views|interface|cbvs|srvs|tsrvs|tuavs)$'
}
$copies = [ordered]@{
    'LICENSE' = 'LICENSE'
    'ATTRIBUTION.md' = 'ATTRIBUTION.md'
    'README.md' = 'README.md'
    'CHANGELOG.md' = 'CHANGELOG.md'
    'scripts/get-runtimes.ps1' = 'scripts\get-runtimes.ps1'
    'licenses/D3D12MA-LICENSE.txt' = 'crates\larp-gpu\d3d12ma\LICENSE.txt'
    'licenses/D3D12MA-NOTICES.txt' = 'crates\larp-gpu\d3d12ma\NOTICES.txt'
    'licenses/VI-Ultrawide-CREDITS.txt' = 'crates\larp-ultrawide\CREDITS.txt'
    'licenses/Save-Garage-NOTICE.txt' = 'launcher\src-tauri\src\xbox_cloud\NOTICE'
    'licenses/libdeflate-LICENSE.txt' = 'native\third-party\libdeflate-1.27\COPYING'
    'licenses/opus-LICENSE.txt' = 'native\third-party\opus-1.5.2\COPYING'
    'licenses/RenoDX-LICENSE.txt' = 'third-party\renodx\LICENSE'
    'licenses/faster-startup-LICENSE.txt' = 'native\third-party\faster-startup\LICENSE'
}

# A release folder where someone installed runtimes or copied personal data is in use.
if (Test-Path -LiteralPath $release) {
    $existing = Get-Item -LiteralPath $release -Force
    if (-not $existing.PSIsContainer -or $existing.FullName -ne $release -or
        ($existing.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Expected a normal release folder at '$release'."
    }
    foreach ($item in Get-ChildItem -LiteralPath $release -Force) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw "Move '$($item.FullName)' out of the release folder before rebuilding."
        }
        if ($item.PSIsContainer -and $subfolders.ContainsKey($item.Name)) {
            foreach ($file in Get-ChildItem -LiteralPath $item.FullName -Force) {
                if ($item.Name -eq 'shader-replace' -and $file.Name -eq 'nvidia-od' -and
                    $file.PSIsContainer -and -not ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                    foreach ($variant in Get-ChildItem -LiteralPath $file.FullName -Force) {
                        if ($variant.PSIsContainer -or ($variant.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
                            "nvidia-od/$($variant.Name)" -ne $shadowVariant) {
                            throw "Move '$($variant.FullName)' out of the release folder before rebuilding."
                        }
                    }
                    continue
                }
                if ($item.Name -eq 'native' -and $file.Name -eq 'D3D12' -and
                    $file.PSIsContainer -and -not ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                    foreach ($runtime in Get-ChildItem -LiteralPath $file.FullName -Force) {
                        if ($runtime.PSIsContainer -or ($runtime.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
                            $runtime.Name -ne 'D3D12Core.dll') {
                            throw "Move '$($runtime.FullName)' out of the release folder before rebuilding."
                        }
                    }
                    continue
                }
                if ($item.Name -eq 'shader-replace' -and $extraDirs -contains $file.Name -and
                    $file.PSIsContainer -and -not ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                    foreach ($variant in Get-ChildItem -LiteralPath $file.FullName -Force) {
                        if ($variant.PSIsContainer -or ($variant.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
                            $variant.Name -notmatch '^[0-9a-f]{16}\.(compute|pixel|vertex|mesh)\.dxil$') {
                            throw "Move '$($variant.FullName)' out of the release folder before rebuilding."
                        }
                    }
                    continue
                }
                if ($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
                    $file.Name -notmatch $subfolders[$item.Name]) {
                    throw "Move '$($file.FullName)' out of the release folder before rebuilding."
                }
            }
        } elseif ($item.PSIsContainer -or $item.Name -notin $rootFiles) {
            throw "Move '$($item.FullName)' out of the release folder before rebuilding."
        }
    }
}

# The launcher restores lost declarations only in the pack it knows by its fingerprint
# (launcher/src-tauri/src/pcsetup.rs): the same sum here, over the names in the order of their bytes,
# each with a NUL and the SHA-256 of its file. Another compiler (dxc) makes another one.
function Get-PackFingerprint([string[]]$Names) {
    $sorted = [string[]]$Names.Clone()
    [Array]::Sort($sorted, [StringComparer]::Ordinal)
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $rows = New-Object IO.MemoryStream
        foreach ($name in $sorted) {
            $row = [Text.Encoding]::ASCII.GetBytes("$name`0") + $sha.ComputeHash([IO.File]::ReadAllBytes($shaderFiles[$name].FullName))
            $rows.Write($row, 0, $row.Length)
        }
        [BitConverter]::ToString($sha.ComputeHash($rows.ToArray())).Replace('-', '').ToLowerInvariant()
    } finally { $sha.Dispose() }
}
$pinSource = Get-Content -Raw (Join-Path $launcherDir 'src-tauri\src\pcsetup.rs')
$stalePins = @(foreach ($pin in @(
        @{ Name = 'PACK_SHA256'; Files = @($shaderFiles.Keys | Where-Object { $_ -notlike '*/*' }) }
        @{ Name = 'PACK_OD_SHA256'; Files = @($shaderFiles.Keys | Where-Object { $_ -notlike '*/*' -or $_ -eq $shadowVariant }) })) {
    $made = Get-PackFingerprint $pin.Files
    if ($pinSource -cnotmatch "const $($pin.Name): &str = `"$made`";") { "$($pin.Name) = $made" }
})

try {
    New-Item -ItemType Directory -Path $payload -Force | Out-Null
    foreach ($folder in $subfolders.Keys) {
        New-Item -ItemType Directory -Path (Join-Path $payload $folder) | Out-Null
    }
    Copy-Item -LiteralPath $exe -Destination (Join-Path $payload 'tequila.exe')
    Copy-Item -LiteralPath $launcherExe -Destination (Join-Path $payload 'tequila-launcher.exe')
    foreach ($name in $copies.Keys) {
        Copy-Item -LiteralPath (Join-Path $repo $copies[$name]) -Destination (Join-Path $payload $name)
    }
    Copy-Item -LiteralPath $d3d12License -Destination (Join-Path $payload 'licenses/D3D12-LICENSE.txt')
    New-Item -ItemType Directory -Path (Join-Path $payload 'native/D3D12') | Out-Null
    foreach ($name in $nativeFiles.Keys) {
        Copy-Item -LiteralPath $nativeFiles[$name] -Destination (Join-Path $payload $name)
    }
    if ($shaderFiles.Contains($shadowVariant)) {
        New-Item -ItemType Directory -Path (Join-Path $payload 'shader-replace/nvidia-od') | Out-Null
    }
    foreach ($sub in $extraDirs) {
        if ($shaderFiles.Keys | Where-Object { $_.StartsWith("$sub/") }) {
            New-Item -ItemType Directory -Path (Join-Path $payload "shader-replace/$sub") | Out-Null
        }
    }
    foreach ($name in $shaderFiles.Keys) {
        Copy-Item -LiteralPath $shaderFiles[$name].FullName -Destination (Join-Path $payload "shader-replace/$name")
    }

    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = Join-Path $stage $zipName
    $entryNames = @('tequila.exe', 'tequila-launcher.exe') + @($nativeFiles.Keys) + @($copies.Keys) +
        @('licenses/D3D12-LICENSE.txt') +
        @($shaderFiles.Keys | ForEach-Object { "shader-replace/$_" })
    $archive = [IO.Compression.ZipFile]::Open($zip, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($entryName in $entryNames) {
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                $archive, (Join-Path $payload $entryName), $entryName, [IO.Compression.CompressionLevel]::Optimal)
        }
    } finally {
        $archive.Dispose()
    }

    # Check what was zipped, not only what was built: every file present, both programs this build.
    $archive = [IO.Compression.ZipFile]::OpenRead($zip)
    try {
        $entries = [hashtable]::new([StringComparer]::Ordinal)
        foreach ($entry in $archive.Entries) { $entries.Add($entry.FullName, $entry) }
        $missing = @($entryNames | Where-Object { -not $entries.ContainsKey($_) })
        if ($missing) { throw "The zip is missing: $($missing -join ', ')." }
        # Verify every non-retired DXIL and declaration against the build outputs,
        # independently of the list used to create the archive.
        foreach ($name in $shaderFiles.Keys) {
            $entry = $entries["shader-replace/$name"]
            if (-not $entry) { throw "Missing zipped shader-replace/$name." }
            $stream = $entry.Open()
            try { $actual = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash }
            finally { $stream.Dispose() }
            if ($actual -ne (Get-FileHash -LiteralPath $shaderFiles[$name].FullName -Algorithm SHA256).Hash) {
                throw "Zipped shader-replace/$name differs from its build output."
            }
        }
        foreach ($name in $nativeFiles.Keys) {
            $stream = $entries[$name].Open()
            try { $actual = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash }
            finally { $stream.Dispose() }
            if ($actual -ne (Get-FileHash -LiteralPath $nativeFiles[$name] -Algorithm SHA256).Hash) {
                throw "Zipped $name differs from its build output."
            }
        }
        foreach ($name in @('tequila.exe', 'tequila-launcher.exe')) {
            $memory = New-Object IO.MemoryStream
            $stream = $entries[$name].Open()
            try { $stream.CopyTo($memory) } finally { $stream.Dispose() }
            Assert-BuildId "zipped $name" $memory.ToArray() $buildId
        }
    } finally {
        $archive.Dispose()
    }

    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash.ToLowerInvariant()
    $sumLines = New-Object System.Collections.Generic.List[string]
    $sumLines.Add("$hash  $zipName")

    $setup = $null
    if ($makensis) {
        $template = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'tequila-setup.nsi')
        $nsi = Join-Path $stage 'tequila-setup.nsi'
        Set-Content -LiteralPath $nsi -Value $template -Encoding UTF8
        $icon = Join-Path $launcherDir 'src-tauri\icons\icon.ico'
        $setup = Join-Path $stage $setupName
        # Derive the uninstaller from the ZIP allowlist. User scripts and
        # custom replacements can share the same directories.
        $uninstallFiles = Join-Path $stage 'uninstall-files.nsh'
        $deletes = foreach ($entryName in $entryNames) {
            if ($entryName -notmatch '^[a-zA-Z0-9_./-]+$' -or $entryName.Contains('..')) {
                throw "Unexpected package name: $entryName"
            }
            'Delete "$INSTDIR\' + $entryName.Replace('/', '\') + '"'
        }
        $deletes += 'RMDir "$INSTDIR\shader-replace\nvidia-od"'
        foreach ($sub in $extraDirs) {
            $deletes += 'RMDir "$INSTDIR\shader-replace\' + $sub + '"'
        }
        # What native starts made from the player's game, gigabytes of it, is no use without
        # TEQUILA (the launcher's list: launcher/src-tauri/src/native.rs, MADE and WORK).
        foreach ($made in @('render.pack', 'render.pack.from', 'render.pack.missing.txt', 'render.pipelines',
                'render.pipelines.from', 'tequila.exe', 'prepared.txt', 'preparing.lock', 'preparing.stop',
                'render.pack*.part', 'render.pipelines*.part', 'vcruntime140.dll', 'vcruntime140_1.dll', 'msvcp140.dll')) {
            $deletes += 'Delete "$INSTDIR\native\' + $made + '"'
        }
        $deletes += 'RMDir /r "$INSTDIR\native\making"'
        $deletes += 'RMDir "$INSTDIR\native\D3D12"'
        $deletes += 'RMDir "$INSTDIR\native"'
        Set-Content -LiteralPath $uninstallFiles -Value $deletes -Encoding ascii
        Invoke-Build $repo @{} {
            & $makensis /V2 "/DVERSION=$version" "/DPAYLOAD=$payload" "/DICON=$icon" "/DOUTFILE=$setup" "/DUNINSTALL_FILES=$uninstallFiles" $nsi
        }
        if (-not (Test-Path -LiteralPath $setup -PathType Leaf) -or (Get-Item -LiteralPath $setup).Length -lt 1MB) {
            throw "NSIS installer '$setup' is missing or unexpectedly small."
        }
        $setupHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $setup).Hash.ToLowerInvariant()
        $sumLines.Add("$setupHash  $setupName")
    }

    $sums = Join-Path $stage 'SHA256SUMS.txt'
    Set-Content -LiteralPath $sums -Value $sumLines -Encoding ascii

    if (Test-Path -LiteralPath $release) { [IO.Directory]::Move($release, $backup) }
    try {
        # A locked old installer must stop a portable-only release before the new
        # folder or zip appears. File.Delete is a no-op when no installer exists.
        if ($SkipInstaller) { [IO.File]::Delete((Join-Path $dist $setupName)) }
        [IO.Directory]::Move($payload, $release)
    } catch {
        if (Test-Path -LiteralPath $backup) { [IO.Directory]::Move($backup, $release) }
        throw
    }
    Move-Item -LiteralPath $zip -Destination (Join-Path $dist $zipName) -Force
    if ($setup) {
        Move-Item -LiteralPath $setup -Destination (Join-Path $dist $setupName) -Force
    }
    Move-Item -LiteralPath $sums -Destination (Join-Path $dist 'SHA256SUMS.txt') -Force
} finally {
    $preserveBackup = (Test-Path -LiteralPath $backup) -and -not (Test-Path -LiteralPath $release)
    if ($preserveBackup) {
        Write-Warning "The previous release folder is still at '$backup'."
    } elseif (Test-Path -LiteralPath $stage -PathType Container) {
        $resolvedStage = (Resolve-Path -LiteralPath $stage).ProviderPath
        if ($resolvedStage -eq $stage -and $resolvedStage.StartsWith("$dist\", [StringComparison]::OrdinalIgnoreCase)) {
            Remove-Item -LiteralPath $resolvedStage -Recurse -Force
        }
    }
}

if ($stalePins) {
    Write-Warning ("launcher/src-tauri/src/pcsetup.rs does not know this shader pack: its launcher cannot restore lost " +
        "declarations. For a release, set these there and build again: $($stalePins -join ', ').")
}
$installerNote = if ($makensis) { ", $(Join-Path $dist $setupName)" } else { '' }
$ltoNote = if ($Lto -ne 'fat' -and -not $SkipBuild) { " Linked with $Lto LTO: for a test, not for a release." } else { '' }
$listNote = if ($SkipBuild) { '' } elseif ($PipelineList) { ' tequila.exe carries a list of pipelines.' } else { ' tequila.exe carries no list of pipelines (-PipelineList).' }
Write-Host "Wrote $(Join-Path $dist $zipName)$installerNote and SHA256SUMS.txt: v$version, build $buildId ($($shaderFiles.Count) shader files).$ltoNote$listNote"
