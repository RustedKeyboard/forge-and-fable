# Generates PWA icons and iOS launch splash screens from existing Tauri icon assets.
# Run via: powershell -ExecutionPolicy Bypass -File scripts/generate-pwa-assets.ps1

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$sourceIcon = Join-Path $root 'src-tauri\icons\app-icon-source.png'
$ios180Source = Join-Path $root 'src-tauri\icons\ios\AppIcon-60x60@3x.png'
$favicon32Source = Join-Path $root 'src-tauri\icons\32x32.png'

$iconsDir = Join-Path $root 'public\icons'
$splashDir = Join-Path $root 'public\splash'

New-Item -ItemType Directory -Force -Path $iconsDir | Out-Null
New-Item -ItemType Directory -Force -Path $splashDir | Out-Null

$bgColor = [System.Drawing.Color]::FromArgb(255, 12, 11, 14) # #0c0b0e obsidian-950

function Save-ResizedIcon {
    param(
        [string]$InputPath,
        [string]$OutputPath,
        [int]$Size,
        [double]$InnerScale = 1.0,
        [bool]$FillBackground = $false
    )

    $src = [System.Drawing.Image]::FromFile($InputPath)
    try {
        $bmp = New-Object System.Drawing.Bitmap($Size, $Size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        try {
            $g = [System.Drawing.Graphics]::FromImage($bmp)
            try {
                $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
                $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
                $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
                $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality

                if ($FillBackground) {
                    $g.Clear($bgColor)
                } else {
                    $g.Clear([System.Drawing.Color]::Transparent)
                }

                $drawSize = [int][Math]::Round($Size * $InnerScale)
                $offset = [int][Math]::Floor(($Size - $drawSize) / 2.0)
                $g.DrawImage($src, $offset, $offset, $drawSize, $drawSize)
            } finally {
                $g.Dispose()
            }
            $bmp.Save($OutputPath, [System.Drawing.Imaging.ImageFormat]::Png)
        } finally {
            $bmp.Dispose()
        }
    } finally {
        $src.Dispose()
    }
}

function Save-SplashImage {
    param(
        [string]$IconPath,
        [string]$OutputPath,
        [int]$Width,
        [int]$Height
    )

    $src = [System.Drawing.Image]::FromFile($IconPath)
    try {
        $bmp = New-Object System.Drawing.Bitmap($Width, $Height, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        try {
            $g = [System.Drawing.Graphics]::FromImage($bmp)
            try {
                $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
                $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
                $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
                $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality

                $g.Clear($bgColor)

                # Subtle warm ember radial glow behind the centered crest
                $minDim = [Math]::Min($Width, $Height)
                $glowSize = [int][Math]::Round($minDim * 0.62)
                $glowX = [int][Math]::Floor(($Width - $glowSize) / 2.0)
                $glowY = [int][Math]::Floor(($Height - $glowSize) / 2.0)
                $path = New-Object System.Drawing.Drawing2D.GraphicsPath
                try {
                    $path.AddEllipse($glowX, $glowY, $glowSize, $glowSize)
                    $brush = New-Object System.Drawing.Drawing2D.PathGradientBrush($path)
                    try {
                        $brush.CenterColor = [System.Drawing.Color]::FromArgb(46, 217, 119, 6) # subtle amber glow
                        $brush.SurroundColors = @([System.Drawing.Color]::FromArgb(0, 12, 11, 14))
                        $g.FillEllipse($brush, $glowX, $glowY, $glowSize, $glowSize)
                    } finally {
                        $brush.Dispose()
                    }
                } finally {
                    $path.Dispose()
                }

                # Centered crest icon (28% of shorter edge)
                $iconSize = [int][Math]::Round($minDim * 0.28)
                $iconX = [int][Math]::Floor(($Width - $iconSize) / 2.0)
                $iconY = [int][Math]::Floor(($Height - $iconSize) / 2.0)
                $g.DrawImage($src, $iconX, $iconY, $iconSize, $iconSize)
            } finally {
                $g.Dispose()
            }
            $bmp.Save($OutputPath, [System.Drawing.Imaging.ImageFormat]::Png)
        } finally {
            $bmp.Dispose()
        }
    } finally {
        $src.Dispose()
    }
}

# 1. Core PWA & iOS icons
if (Test-Path $favicon32Source) {
    Copy-Item -Force $favicon32Source (Join-Path $iconsDir 'favicon-32x32.png')
} else {
    Save-ResizedIcon -InputPath $sourceIcon -OutputPath (Join-Path $iconsDir 'favicon-32x32.png') -Size 32
}

if (Test-Path $ios180Source) {
    Copy-Item -Force $ios180Source (Join-Path $iconsDir 'apple-touch-icon-180x180.png')
} else {
    Save-ResizedIcon -InputPath $sourceIcon -OutputPath (Join-Path $iconsDir 'apple-touch-icon-180x180.png') -Size 180 -FillBackground $true
}

Save-ResizedIcon -InputPath $sourceIcon -OutputPath (Join-Path $iconsDir 'icon-192x192.png') -Size 192 -FillBackground $true
Save-ResizedIcon -InputPath $sourceIcon -OutputPath (Join-Path $iconsDir 'icon-512x512.png') -Size 512 -FillBackground $true
Save-ResizedIcon -InputPath $sourceIcon -OutputPath (Join-Path $iconsDir 'icon-maskable-512x512.png') -Size 512 -InnerScale 0.80 -FillBackground $true

# 2. iOS portrait launch splash screens (dark obsidian crest)
$splashSpecs = @(
    @{ Name = 'iphone-se-750x1334.png';          W = 750;  H = 1334 },
    @{ Name = 'iphone-13-14-1170x2532.png';      W = 1170; H = 2532 },
    @{ Name = 'iphone-14pro-15-16-1179x2556.png'; W = 1179; H = 2556 },
    @{ Name = 'iphone-16pro-1206x2622.png';      W = 1206; H = 2622 },
    @{ Name = 'iphone-14plus-15plus-1284x2778.png'; W = 1284; H = 2778 },
    @{ Name = 'iphone-15promax-16plus-1290x2796.png'; W = 1290; H = 2796 },
    @{ Name = 'iphone-16promax-1320x2868.png';   W = 1320; H = 2868 },
    @{ Name = 'ipad-air-1640x2360.png';          W = 1640; H = 2360 },
    @{ Name = 'ipad-pro-11-1668x2388.png';       W = 1668; H = 2388 },
    @{ Name = 'ipad-pro-13-2048x2732.png';       W = 2048; H = 2732 }
)

foreach ($spec in $splashSpecs) {
    $outFile = Join-Path $splashDir $spec.Name
    Save-SplashImage -IconPath $sourceIcon -OutputPath $outFile -Width $spec.W -Height $spec.H
}

Write-Host "Generated PWA icons in $iconsDir and $($splashSpecs.Count) iOS splash screens in $splashDir."
