param(
    [ValidateSet("android", "windows", "both")]
    [string]$Target = "android",
    [switch]$Hexagon,
    [switch]$Vulkan,
    [switch]$OpenCL,
    [string]$AndroidAbi = "arm64-v8a",
    [int]$AndroidPlatform = 28
)

$ErrorActionPreference = "Stop"

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
$BridgeDir = Join-Path $RepoRoot "native\sd-bridge"
$UpstreamDir = Join-Path $BridgeDir "third_party\stable-diffusion.cpp"

function Find-Tool([string]$Name, [string[]]$ExtraPaths) {
    $cmd = Get-Command $Name -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    foreach ($p in $ExtraPaths) {
        if ($p -and (Test-Path $p)) { return $p }
    }
    throw "Required tool '$Name' not found. Install it or add it to PATH."
}

$CmakeExe = Find-Tool "cmake" @(
    "$env:APPDATA\Python\Python314\site-packages\cmake\data\bin\cmake.exe",
    "$env:APPDATA\Python\Python313\site-packages\cmake\data\bin\cmake.exe",
    "$env:APPDATA\Python\Python312\site-packages\cmake\data\bin\cmake.exe",
    "C:\Program Files\CMake\bin\cmake.exe"
)

$NinjaExe = Find-Tool "ninja" @(
    "$env:APPDATA\Python\Python314\Scripts\ninja.exe",
    "$env:APPDATA\Python\Python313\Scripts\ninja.exe",
    "$env:APPDATA\Python\Python312\Scripts\ninja.exe"
)

$SdCppCommit = "400a53052b71177602590abfb33f8a39829d7d0a"

if (-not (Test-Path (Join-Path $UpstreamDir "CMakeLists.txt"))) {
    Write-Host "Fetching pinned stable-diffusion.cpp ($SdCppCommit) + ggml submodule..." -ForegroundColor Cyan
    New-Item -ItemType Directory -Force -Path $UpstreamDir | Out-Null
    Push-Location $UpstreamDir
    try {
        git init
        git remote add origin https://github.com/leejet/stable-diffusion.cpp.git
        git fetch --depth 1 origin $SdCppCommit
        if ($LASTEXITCODE -ne 0) { throw "git fetch failed for stable-diffusion.cpp ($SdCppCommit)" }
        git checkout FETCH_HEAD
        if ($LASTEXITCODE -ne 0) { throw "git checkout failed for stable-diffusion.cpp ($SdCppCommit)" }
        git submodule update --init --depth 1 ggml
        if ($LASTEXITCODE -ne 0) { throw "git submodule init failed for ggml" }
    } finally {
        Pop-Location
    }
}

function Build-Android {
    $NdkPath = $env:NDK_HOME
    if (-not $NdkPath) { $NdkPath = $env:ANDROID_NDK_HOME }
    if (-not $NdkPath) {
        $sdkNdkRoot = Join-Path $env:LOCALAPPDATA "Android\Sdk\ndk"
        if (Test-Path $sdkNdkRoot) {
            $latest = Get-ChildItem $sdkNdkRoot -Directory | Sort-Object Name -Descending | Select-Object -First 1
            if ($latest) { $NdkPath = $latest.FullName }
        }
    }
    if (-not $NdkPath -or -not (Test-Path $NdkPath)) {
        throw "Android NDK not found. Set NDK_HOME or install Android NDK via Android Studio."
    }

    $Toolchain = Join-Path $NdkPath "build\cmake\android.toolchain.cmake"
    $BuildDir = Join-Path $BridgeDir "build-android-$AndroidAbi"
    $OutDir = Join-Path $RepoRoot "src-tauri\gen\android\app\src\main\jniLibs\$AndroidAbi"
    New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

    $cmakeArgs = @(
        "-S", $BridgeDir,
        "-B", $BuildDir,
        "-G", "Ninja",
        "-DCMAKE_MAKE_PROGRAM=$NinjaExe",
        "-DCMAKE_TOOLCHAIN_FILE=$Toolchain",
        "-DANDROID_ABI=$AndroidAbi",
        "-DANDROID_PLATFORM=android-$AndroidPlatform",
        "-DANDROID_STL=c++_static",
        "-DCMAKE_BUILD_TYPE=Release",
        "-DGGML_NATIVE=OFF",
        "-DGGML_LLAMAFILE=OFF"
    )
    if ($Hexagon) {
        $HexagonSdk = $env:HEXAGON_SDK_ROOT
        if (-not $HexagonSdk -or -not (Test-Path $HexagonSdk)) {
            throw "HEXAGON_SDK_ROOT is required for -Hexagon builds. Install Qualcomm Hexagon SDK and set `$env:HEXAGON_SDK_ROOT."
        }
        $cmakeArgs += "-DGGML_HEXAGON=ON"
        $cmakeArgs += "-DHEXAGON_SDK_ROOT=$HexagonSdk"
    }
    if ($Vulkan) {
        $cmakeArgs += "-DSD_VULKAN=ON"
    }
    if ($OpenCL) {
        $cmakeArgs += "-DSD_OPENCL=ON"
    }

    Write-Host "Configuring Android ($AndroidAbi) libforge_sd.so..." -ForegroundColor Cyan
    & $CmakeExe @cmakeArgs
    if ($LASTEXITCODE -ne 0) { throw "CMake configure failed for Android" }

    Write-Host "Building Android ($AndroidAbi) libforge_sd.so..." -ForegroundColor Cyan
    & $CmakeExe --build $BuildDir --target forge_sd --parallel
    if ($LASTEXITCODE -ne 0) { throw "CMake build failed for Android" }

    $BuiltSo = Get-ChildItem $BuildDir -Recurse -Filter "libforge_sd.so" | Select-Object -First 1
    if (-not $BuiltSo) { throw "libforge_sd.so was not produced in $BuildDir" }

    $DestSo = Join-Path $OutDir "libforge_sd.so"
    Copy-Item -Force $BuiltSo.FullName $DestSo

    $StripExe = Join-Path $NdkPath "toolchains\llvm\prebuilt\windows-x86_64\bin\llvm-strip.exe"
    if (Test-Path $StripExe) {
        & $StripExe --strip-unneeded $DestSo
        if ($LASTEXITCODE -ne 0) { throw "llvm-strip failed on $DestSo" }
    }

    if ($Hexagon) {
        $Skels = @(Get-ChildItem $BuildDir -Recurse -Filter "libggml-htp-v*.so" -ErrorAction SilentlyContinue)
        foreach ($skel in $Skels) {
            $destSkel = Join-Path $OutDir $skel.Name
            # Never strip Hexagon DSP ELFs with ARM64 llvm-strip.
            Copy-Item -Force $skel.FullName $destSkel
            Write-Host "Installed Hexagon DSP skel -> $destSkel ($($skel.Length) bytes)" -ForegroundColor Green
        }
    }

    Write-Host "Installed Android isolated SD runtime -> $DestSo ($((Get-Item $DestSo).Length) bytes)" -ForegroundColor Green
}

function Build-Windows {
    $BuildDir = Join-Path $BridgeDir "build-windows-x64"
    $cmakeArgs = @(
        "-S", $BridgeDir,
        "-B", $BuildDir,
        "-DCMAKE_BUILD_TYPE=Release",
        "-DGGML_NATIVE=OFF"
    )
    if ($Hexagon) {
        $HexagonSdk = $env:HEXAGON_SDK_ROOT
        if (-not $HexagonSdk -or -not (Test-Path $HexagonSdk)) {
            throw "HEXAGON_SDK_ROOT is required for -Hexagon builds. Install Qualcomm Hexagon SDK and set `$env:HEXAGON_SDK_ROOT."
        }
        $cmakeArgs += "-DGGML_HEXAGON=ON"
        $cmakeArgs += "-DHEXAGON_SDK_ROOT=$HexagonSdk"
    }
    if ($Vulkan) {
        $cmakeArgs += "-DSD_VULKAN=ON"
    }
    if ($OpenCL) {
        $cmakeArgs += "-DSD_OPENCL=ON"
    }

    Write-Host "Configuring Windows x64 forge_sd.dll..." -ForegroundColor Cyan
    & $CmakeExe @cmakeArgs
    if ($LASTEXITCODE -ne 0) { throw "CMake configure failed for Windows" }

    Write-Host "Building Windows x64 forge_sd.dll..." -ForegroundColor Cyan
    & $CmakeExe --build $BuildDir --config Release --target forge_sd --parallel
    if ($LASTEXITCODE -ne 0) { throw "CMake build failed for Windows" }

    $BuiltDll = Get-ChildItem $BuildDir -Recurse -Filter "forge_sd.dll" | Select-Object -First 1
    if (-not $BuiltDll) { throw "forge_sd.dll was not produced in $BuildDir" }

    foreach ($destFolder in @("target\debug", "target\release")) {
        $fullDest = Join-Path $RepoRoot $destFolder
        if (Test-Path $fullDest) {
            Copy-Item -Force $BuiltDll.FullName (Join-Path $fullDest "forge_sd.dll")
            Write-Host "Copied forge_sd.dll -> $(Join-Path $fullDest 'forge_sd.dll')" -ForegroundColor Green
        }
    }
}

if ($Target -eq "android" -or $Target -eq "both") {
    Build-Android
}
if ($Target -eq "windows" -or $Target -eq "both") {
    Build-Windows
}
