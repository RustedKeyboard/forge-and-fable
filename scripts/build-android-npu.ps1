param(
    [switch]$Hexagon,
    [switch]$Vulkan,
    [switch]$OpenCL,
    [switch]$DebugBuild,
    [switch]$ApkOnly,
    [switch]$BuildSdBridge,
    [switch]$SkipSdBridge,
    [switch]$CheckOnly,
    [string]$AndroidAbi = "arm64-v8a",
    [int]$AndroidPlatform = 28
)

$ErrorActionPreference = "Stop"

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
$JniLibsDir = Join-Path $RepoRoot "src-tauri\gen\android\app\src\main\jniLibs\$AndroidAbi"
$ManifestPath = Join-Path $RepoRoot "src-tauri\gen\android\app\src\main\AndroidManifest.xml"

function Resolve-AndroidNdk {
    $candidates = @(
        $env:NDK_HOME,
        $env:ANDROID_NDK_HOME
    )
    foreach ($c in $candidates) {
        if ($c -and (Test-Path $c)) { return $c }
    }
    $sdkNdkRoot = Join-Path $env:LOCALAPPDATA "Android\Sdk\ndk"
    if (Test-Path $sdkNdkRoot) {
        $latest = Get-ChildItem $sdkNdkRoot -Directory | Sort-Object Name -Descending | Select-Object -First 1
        if ($latest) { return $latest.FullName }
    }
    return $null
}

function Resolve-AndroidSdk {
    $candidates = @(
        $env:ANDROID_HOME,
        $env:ANDROID_SDK_ROOT,
        (Join-Path $env:LOCALAPPDATA "Android\Sdk")
    )
    foreach ($c in $candidates) {
        if ($c -and (Test-Path $c)) { return $c }
    }
    return $null
}

function Resolve-HexagonSdk {
    if ($env:HEXAGON_SDK_ROOT -and (Test-Path $env:HEXAGON_SDK_ROOT)) {
        return $env:HEXAGON_SDK_ROOT
    }
    foreach ($base in @(
        "E:\Qualcomm\Hexagon_SDK",
        "C:\Qualcomm\Hexagon_SDK",
        "$env:USERPROFILE\Qualcomm\Hexagon_SDK"
    )) {
        if (Test-Path $base) {
            $latest = Get-ChildItem $base -Directory | Sort-Object Name -Descending | Select-Object -First 1
            if ($latest) { return $latest.FullName }
        }
    }
    return $null
}

function Resolve-LibClang {
    if ($env:LIBCLANG_PATH -and (Test-Path $env:LIBCLANG_PATH)) {
        return $env:LIBCLANG_PATH
    }
    foreach ($candidate in @(
        "C:\Program Files\LLVM\bin\libclang.dll",
        "E:\LLVM\bin\libclang.dll",
        "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\Llvm\x64\bin\libclang.dll",
        "C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Tools\Llvm\x64\bin\libclang.dll",
        "$env:APPDATA\Python\Python314\site-packages\clang\native\libclang.dll",
        "$env:APPDATA\Python\Python313\site-packages\clang\native\libclang.dll",
        "$env:APPDATA\Python\Python312\site-packages\clang\native\libclang.dll"
    )) {
        if (Test-Path $candidate) { return (Split-Path $candidate -Parent) }
    }
    return $null
}

function Resolve-Cmake {
    $cmd = Get-Command cmake -ErrorAction SilentlyContinue
    if ($cmd) { return (Split-Path $cmd.Source -Parent) }
    foreach ($candidate in @(
        "C:\Program Files\CMake\bin\cmake.exe",
        "$env:APPDATA\Python\Python314\site-packages\cmake\data\bin\cmake.exe",
        "$env:APPDATA\Python\Python313\site-packages\cmake\data\bin\cmake.exe",
        "$env:APPDATA\Python\Python312\site-packages\cmake\data\bin\cmake.exe",
        "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe",
        "C:\Program Files\Microsoft Visual Studio\2022\Community\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe"
    )) {
        if (Test-Path $candidate) { return (Split-Path $candidate -Parent) }
    }
    return $null
}

function Resolve-Ninja {
    $cmd = Get-Command ninja -ErrorAction SilentlyContinue
    if ($cmd) { return (Split-Path $cmd.Source -Parent) }
    foreach ($candidate in @(
        "$env:APPDATA\Python\Python314\Scripts\ninja.exe",
        "$env:APPDATA\Python\Python313\Scripts\ninja.exe",
        "$env:APPDATA\Python\Python312\Scripts\ninja.exe"
    )) {
        if (Test-Path $candidate) { return (Split-Path $candidate -Parent) }
    }
    return $null
}

$AndroidSdk = Resolve-AndroidSdk
$AndroidNdk = Resolve-AndroidNdk
$HexagonSdk = Resolve-HexagonSdk
$LibClangDir = Resolve-LibClang
$CmakeDir = Resolve-Cmake
$NinjaDir = Resolve-Ninja

# If the caller did not pick an explicit accelerator flag, default to Hexagon NPU when installed.
if (-not $Hexagon -and -not $Vulkan -and -not $OpenCL) {
    if ($HexagonSdk) {
        $Hexagon = $true
    }
}

Write-Host "=== Forge & Fable Android NPU / GPU Build Preflight ===" -ForegroundColor Cyan
Write-Host ("  Android SDK       : " + ($(if ($AndroidSdk) { $AndroidSdk } else { "NOT FOUND" })))
Write-Host ("  Android NDK       : " + ($(if ($AndroidNdk) { $AndroidNdk } else { "NOT FOUND" })))
Write-Host ("  CMake             : " + ($(if ($CmakeDir) { $CmakeDir } else { "NOT FOUND (needed for llama-cpp-sys-2)" })))
Write-Host ("  LLVM libclang     : " + ($(if ($LibClangDir) { $LibClangDir } else { "NOT FOUND (install LLVM or set LIBCLANG_PATH for llama-cpp-sys-2)" })))
Write-Host ("  Hexagon SDK       : " + ($(if ($HexagonSdk) { $HexagonSdk } else { "NOT FOUND (needed for -Hexagon)" })))
Write-Host ("  Vulkan SDK        : " + ($(if ($env:VULKAN_SDK) { $env:VULKAN_SDK } else { "NOT SET (optional; needed for -Vulkan)" })))
Write-Host ("  Selected Backends : Hexagon=$Hexagon, Vulkan=$Vulkan, OpenCL=$OpenCL")

if (Test-Path $ManifestPath) {
    $manifestRaw = Get-Content -Raw $ManifestPath
    $hasCdsprpc = $manifestRaw -match 'libcdsprpc\.so'
    Write-Host ("  Manifest cdsprpc  : " + ($(if ($hasCdsprpc) { "OK (libcdsprpc.so declared)" } else { "MISSING" })))
}

$existingSkels = @()
if (Test-Path $JniLibsDir) {
    $existingSkels = @(Get-ChildItem $JniLibsDir -Filter "libggml-htp-v*.so" -ErrorAction SilentlyContinue)
}
Write-Host ("  Bundled HTP skels : " + ($(if ($existingSkels.Count -gt 0) { ($existingSkels.Name -join ", ") } else { "none yet in $JniLibsDir" })))

if ($CheckOnly) {
    if (-not $HexagonSdk) {
        Write-Host ""
        Write-Host "To enable Qualcomm Snapdragon Hexagon NPU (ggml-hexagon):" -ForegroundColor Yellow
        Write-Host "  1. Install Qualcomm Hexagon SDK (6.x) via Qualcomm Package Manager (QPM)."
        Write-Host "  2. Set `$env:HEXAGON_SDK_ROOT = 'C:\Qualcomm\Hexagon_SDK\6.x.x.x'"
        Write-Host "  3. Re-run: powershell -ExecutionPolicy Bypass -File scripts\build-android-npu.ps1 -Hexagon -ApkOnly"
        Write-Host ""
        Write-Host "For GPU-only fallback without Hexagon SDK (Snapdragon Adreno / Mali / Xclipse):" -ForegroundColor Yellow
        Write-Host "  powershell -ExecutionPolicy Bypass -File scripts\build-android-npu.ps1 -Vulkan -ApkOnly"
        Write-Host "  powershell -ExecutionPolicy Bypass -File scripts\build-android-npu.ps1 -OpenCL -ApkOnly"
    }
    exit 0
}

if (-not $AndroidSdk) {
    throw "Android SDK not found. Set ANDROID_HOME or install Android SDK via Android Studio."
}
if (-not $AndroidNdk) {
    throw "Android NDK not found. Set NDK_HOME or install Android NDK via Android Studio."
}
if (-not $Hexagon -and -not $Vulkan -and -not $OpenCL) {
    throw @"
No Android accelerator selected and HEXAGON_SDK_ROOT was not found.
Specify one or more flags:
  -Hexagon  (Qualcomm Snapdragon NPU via ggml-hexagon; requires HEXAGON_SDK_ROOT)
  -Vulkan   (Adreno/Mali/Xclipse GPU offload via local-llama-vulkan)
  -OpenCL   (Qualcomm Adreno GPU offload via local-llama-opencl)
Or run with -CheckOnly to inspect detected SDK paths.
"@
}

$env:ANDROID_HOME = $AndroidSdk
$env:NDK_HOME = $AndroidNdk
$env:ANDROID_NDK_HOME = $AndroidNdk
if ($LibClangDir) {
    $env:LIBCLANG_PATH = $LibClangDir
}
if ($CmakeDir -and ($env:PATH -notlike "*$CmakeDir*")) {
    $env:PATH = "$CmakeDir;$env:PATH"
}
if ($NinjaDir -and ($env:PATH -notlike "*$NinjaDir*")) {
    $env:PATH = "$NinjaDir;$env:PATH"
}

$cargoFeatures = New-Object System.Collections.Generic.List[string]
if ($Vulkan) {
    $cargoFeatures.Add("local-llama-vulkan")
}
if ($OpenCL) {
    $cargoFeatures.Add("local-llama-opencl")
}

if ($Hexagon) {
    if (-not $HexagonSdk) {
        throw "HEXAGON_SDK_ROOT is required for -Hexagon builds. Install Qualcomm Hexagon SDK (6.x) and set `$env:HEXAGON_SDK_ROOT."
    }
    $env:HEXAGON_SDK_ROOT = $HexagonSdk
    # Forwarded automatically by llama-cpp-sys-2/build.rs into CMake (`-DGGML_HEXAGON=ON`
    # and `-DCMAKE_PROJECT_INCLUDE=.../hexagon-env.cmake` to bridge HEXAGON_SDK_ROOT).
    $env:GGML_HEXAGON = "ON"
    $hexagonEnvCmake = Join-Path $RepoRoot "scripts\cmake\hexagon-env.cmake"
    if (Test-Path $hexagonEnvCmake) {
        $env:CMAKE_PROJECT_INCLUDE = ($hexagonEnvCmake -replace '\\', '/')
    }
    Write-Host "Enabled Qualcomm Hexagon NPU backend (GGML_HEXAGON=ON, HEXAGON_SDK_ROOT=$HexagonSdk)" -ForegroundColor Green
}

$profile = if ($DebugBuild) { "debug" } else { "release" }

function Sync-HexagonSkels {
    param([string]$ProfileName)

    $searchRoot = Join-Path $RepoRoot "target\aarch64-linux-android\$ProfileName\build"
    if (-not (Test-Path $searchRoot)) {
        return @()
    }
    $skels = @(Get-ChildItem $searchRoot -Recurse -Filter "libggml-htp-v*.so" -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime -Descending)

    if ($skels.Count -eq 0) {
        return @()
    }

    New-Item -ItemType Directory -Force -Path $JniLibsDir | Out-Null
    $copied = New-Object System.Collections.Generic.List[string]
    $seen = @{}
    foreach ($skel in $skels) {
        if (-not $seen.ContainsKey($skel.Name)) {
            $seen[$skel.Name] = $true
            $dest = Join-Path $JniLibsDir $skel.Name
            # Never run ARM64 llvm-strip on Hexagon DSP ELFs!
            Copy-Item -Force $skel.FullName $dest
            $copied.Add($skel.Name)
            Write-Host "Bundled Hexagon DSP skel -> $dest ($($skel.Length) bytes)" -ForegroundColor Green
        }
    }
    return $copied
}

# Build symbol-isolated Stable Diffusion bridge whenever explicitly requested or missing from jniLibs.
$ExistingSdSo = Join-Path $JniLibsDir "libforge_sd.so"
if (-not $SkipSdBridge -and ($BuildSdBridge -or -not (Test-Path $ExistingSdSo))) {
    $sdArgs = @("-Target", "android", "-AndroidAbi", $AndroidAbi, "-AndroidPlatform", $AndroidPlatform)
    if ($Hexagon) { $sdArgs += "-Hexagon" }
    if ($Vulkan) { $sdArgs += "-Vulkan" }
    if ($OpenCL) { $sdArgs += "-OpenCL" }
    Write-Host "Building Android libforge_sd.so for $AndroidAbi..." -ForegroundColor Cyan
    & (Join-Path $PSScriptRoot "build-sd-bridge.ps1") @sdArgs
    if ($LASTEXITCODE -ne 0) { throw "build-sd-bridge.ps1 failed" }
}

Push-Location $RepoRoot
try {
    # When building with Hexagon, pre-compile llama-cpp-sys-2/rpg-llm for aarch64-linux-android
    # so `libggml-htp-v*.so` skels are produced and staged into `jniLibs/arm64-v8a/` BEFORE
    # Tauri invokes Gradle to package the APK.
    if ($Hexagon) {
        Write-Host "Pre-building rpg-llm for aarch64-linux-android to generate Hexagon HTP skels..." -ForegroundColor Cyan
        $preFeatures = New-Object System.Collections.Generic.List[string]
        $preFeatures.Add("local-llama")
        $preFeatures.Add("android-static-stdcxx")
        foreach ($f in $cargoFeatures) {
            if (-not $preFeatures.Contains($f)) { $preFeatures.Add($f) }
        }
        $preArgs = @("build", "-p", "rpg-llm", "--target", "aarch64-linux-android", "--features", ($preFeatures -join ","))
        if (-not $DebugBuild) { $preArgs += "--release" }
        & cargo @preArgs
        if ($LASTEXITCODE -ne 0) {
            throw "Pre-build of rpg-llm with GGML_HEXAGON=ON failed."
        }
        $staged = Sync-HexagonSkels -ProfileName $profile
        if ($staged.Count -eq 0) {
            Write-Warning "GGML_HEXAGON=ON completed, but no libggml-htp-v*.so skels were found under target\aarch64-linux-android\$profile\build. Verify Hexagon SDK toolchain setup."
        }
    }

    $tauriArgs = @("tauri", "android", "build", "--target", "aarch64")
    if ($DebugBuild) { $tauriArgs += "--debug" }
    if ($ApkOnly) { $tauriArgs += "--apk" }
    if ($cargoFeatures.Count -gt 0) {
        $tauriArgs += @("--", "--features", ($cargoFeatures -join ","))
    }

    Write-Host ("Running: npx " + ($tauriArgs -join " ")) -ForegroundColor Cyan
    & npx @tauriArgs
    if ($LASTEXITCODE -ne 0) {
        throw "Tauri Android build failed with exit code $LASTEXITCODE"
    }

    if ($Hexagon) {
        # Ensure any updated skels from the full app build are also mirrored into jniLibs.
        [void](Sync-HexagonSkels -ProfileName $profile)
    }

    Write-Host ""
    Write-Host "Android build finished! Install the APK on a Snapdragon device and open:" -ForegroundColor Green
    Write-Host "  Settings -> On-Device Models -> NPU & Inference Backend Verification" -ForegroundColor Green
} finally {
    Pop-Location
}
