$ErrorActionPreference = "Stop"

$katexVer = "0.16.21"
$mermaidVer = "11.12.0"

$katexDir = Join-Path $PSScriptRoot "..\assets\vendor\katex"
$fontsDir = Join-Path $katexDir "fonts"
$mermaidDir = Join-Path $PSScriptRoot "..\assets\vendor\mermaid"

New-Item -ItemType Directory -Force -Path $katexDir, $fontsDir, $mermaidDir | Out-Null

function Compress-GzipFile {
    param(
        [string]$InputPath,
        [string]$OutputPath
    )
    $bytes = [System.IO.File]::ReadAllBytes($InputPath)
    $outStream = [System.IO.File]::Create($OutputPath)
    try {
        $gzip = New-Object System.IO.Compression.GzipStream($outStream, [System.IO.Compression.CompressionLevel]::Optimal)
        try {
            $gzip.Write($bytes, 0, $bytes.Length)
        } finally {
            $gzip.Dispose()
        }
    } finally {
        $outStream.Dispose()
    }
}

Write-Host "Fetching KaTeX v$katexVer..."
$katexBase = "https://cdn.jsdelivr.net/npm/katex@$katexVer/dist"
$katexCssPath = Join-Path $katexDir "katex.min.css"
$katexJsTmp = Join-Path $katexDir "katex.min.js"
$katexJsGz = Join-Path $katexDir "katex.min.js.gz"

Invoke-WebRequest -Uri "$katexBase/katex.min.css" -OutFile $katexCssPath -UseBasicParsing
Invoke-WebRequest -Uri "$katexBase/katex.min.js" -OutFile $katexJsTmp -UseBasicParsing
Compress-GzipFile -InputPath $katexJsTmp -OutputPath $katexJsGz
Remove-Item $katexJsTmp -Force

$cssContent = [System.IO.File]::ReadAllText($katexCssPath)
$fontMatches = [regex]::Matches($cssContent, 'fonts/([A-Za-z0-9_\-]+\.woff2)')
$uniqueFonts = $fontMatches | ForEach-Object { $_.Groups[1].Value } | Select-Object -Unique
if ($uniqueFonts.Count -eq 0) {
    throw "No .woff2 font references found in katex.min.css"
}

foreach ($font in $uniqueFonts) {
    $dest = Join-Path $fontsDir $font
    Write-Host "Fetching KaTeX font $font..."
    Invoke-WebRequest -Uri "$katexBase/fonts/$font" -OutFile $dest -UseBasicParsing
}

Write-Host "Fetching Mermaid v$mermaidVer..."
$mermaidTmp = Join-Path $mermaidDir "mermaid.min.js"
$mermaidGz = Join-Path $mermaidDir "mermaid.min.js.gz"
Invoke-WebRequest -Uri "https://cdn.jsdelivr.net/npm/mermaid@$mermaidVer/dist/mermaid.min.js" -OutFile $mermaidTmp -UseBasicParsing
Compress-GzipFile -InputPath $mermaidTmp -OutputPath $mermaidGz
Remove-Item $mermaidTmp -Force

Write-Host "Vendor assets fetched successfully."
