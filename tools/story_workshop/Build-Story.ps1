# Windows PowerShell 5.1+. Use this script from the local story kit.
# The editable folder stays separate from the published example.
[CmdletBinding()]
param(
    [string]$Kit,
    [switch]$Play,
    [switch]$Export,
    [ValidatePattern('\A[A-Za-z0-9][A-Za-z0-9_-]{0,47}\z')]
    [string]$Project = 'Storywatch'
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
# Windows PowerShell 5.1 may expand default parameters before PSScriptRoot is set.
if ([string]::IsNullOrWhiteSpace($Kit)) {
    $Kit = Split-Path -Parent $PSScriptRoot
}
$Kit = (Resolve-Path -LiteralPath $Kit).Path
$studio = Join-Path $Kit 'OreoStudio.exe'
$game = Join-Path $Kit 'Oreo.exe'
$src = Join-Path (Join-Path $Kit 'Mods') $Project
foreach ($item in @($studio,$game,(Join-Path $src 'flow.json'),(Join-Path $src 'Plugins\Radio\game.json'))) {
    if (!(Test-Path -LiteralPath $item -PathType Leaf)) { throw "Missing file $item" }
}
$utf8 = [Text.UTF8Encoding]::new($false)
[Console]::OutputEncoding = $utf8
# Story sources are assembled in an isolated directory. They are never
# overwritten by the package or substituted into a running campaign.
if (Test-Path -LiteralPath (Join-Path $src 'Story.json') -PathType Leaf) {
    $runner = Join-Path $Kit 'Tools\runtime\python.exe'
    $main = Join-Path $Kit 'Tools\live\rehearse.py'
    if (!(Test-Path -LiteralPath $runner -PathType Leaf)) {
        $runner = (Get-Command -Name 'python.exe' -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
    }
    if (!(Test-Path -LiteralPath $main -PathType Leaf)) { throw "Missing story assembler $main" }
    $package = & $runner -I -S -B $main --kit $Kit --project $Project --export
    if ($LASTEXITCODE -or !$package -or !(Test-Path -LiteralPath $package -PathType Leaf)) {
        throw 'Story preflight or package verification failed'
    }
    Write-Output "Verified $package"
    if ($Export) { Write-Output "Exported $package" }
    if ($Play) {
        if (!$env:OREO_STUDIO_VOICE_VOLUME) { $env:OREO_STUDIO_VOICE_VOLUME='82' }
        & $studio --campaign $package --game $game
        if ($LASTEXITCODE) { throw "Campaign returned $LASTEXITCODE" }
    }
    return
}

$owner = [Diagnostics.ProcessStartInfo]::new()
$owner.WorkingDirectory = $Kit
$owner.FileName = $studio
$owner.Arguments = '--mod "Mods\' + $Project + '" --serve --game "Oreo.exe"'
$owner.UseShellExecute = $false
$owner.CreateNoWindow = $true
$owner.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
$owner.RedirectStandardInput = $true
$owner.RedirectStandardOutput = $true
$owner.StandardOutputEncoding = $utf8
$owner.EnvironmentVariables.Remove('OREO_STUDIO_VOICE_VOLUME')
$process = [Diagnostics.Process]::Start($owner)

function Invoke-StoryWorkshopMethod([int]$Sequence, [string]$Method, [hashtable]$Parameters) {
    $packet = @{jsonrpc='2.0'; id=$Sequence; method=$Method; params=$Parameters} | ConvertTo-Json -Depth 5 -Compress
    # Use UTF-8 independent of the machine's console code page.
    $bytes = $utf8.GetBytes($packet + [Environment]::NewLine)
    $process.StandardInput.BaseStream.Write($bytes,0,$bytes.Length)
    $process.StandardInput.BaseStream.Flush()
    $line = $process.StandardOutput.ReadLineAsync()
    if (!$line.Wait(120000)) { throw "Timed out calling $Method" }
    if (!$line.Result) { throw "Studio closed while calling $Method" }
    $reply = ConvertFrom-Json -InputObject $line.Result
    if ($reply.id -ne $Sequence) { throw "Unexpected response to $Method" }
    if ($reply.PSObject.Properties['error']) { throw $reply.error.message }
    return $reply.result
}

try {
    $index = Invoke-StoryWorkshopMethod 1 'project.index' @{}
    $build = Invoke-StoryWorkshopMethod 2 'pack.build' @{base=$index.revision}
    $receipt = Invoke-StoryWorkshopMethod 3 'pack.verify' @{id=$build.id}
    if (!$receipt.verified -or $receipt.id -ne $build.id -or $build.id -notmatch '^[0-9a-f]{64}$') {
        throw 'Workshop could not verify the package.'
    }
    $package = (Resolve-Path -LiteralPath $build.path).Path
    if ((Split-Path -Leaf $package) -ne ($build.id + '.oreopak')) { throw 'Invalid package path' }
    if ((Get-Item -LiteralPath $package).Length -ne $receipt.bytes) { throw 'Package was modified' }
    $null = Invoke-StoryWorkshopMethod 4 'system.shutdown' @{}
}
finally {
    $process.StandardInput.Close()
    if (!$process.WaitForExit(10000)) { $process.Kill(); $process.WaitForExit() }
    $process.Dispose()
}
Write-Output "Verified $package"
if ($Export) {
    $dir = Join-Path $Kit 'Builds'
    $null = [IO.Directory]::CreateDirectory($dir)
    $target = Join-Path $dir ($Project + '-' + $build.id.Substring(0,16) + '.oreopak')
    if (!(Test-Path -LiteralPath $target)) {
        [IO.File]::Copy($package, $target, $false)
    }
    if ((Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash -ne $build.id) {
        throw "Another file occupies $target. No existing export was overwritten."
    }
    Write-Output "Exported $target"
}
if ($Play) {
    if (!$env:OREO_STUDIO_VOICE_VOLUME) { $env:OREO_STUDIO_VOICE_VOLUME='82' }
    & $studio --campaign $package --game $game
}
