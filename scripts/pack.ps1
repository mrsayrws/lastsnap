param(
    [Parameter(Mandatory = $true)][string]$SetupExe,
    [Parameter(Mandatory = $true)][string]$AppExe,
    [Parameter(Mandatory = $true)][string]$OutExe
)
# Appends the app payload + 24-byte trailer (u64 length + magic) to the setup
# host so a single executable installs LastSnap without any external files.
$ErrorActionPreference = "Stop"
$setup = [IO.File]::ReadAllBytes((Resolve-Path $SetupExe))
$app = [IO.File]::ReadAllBytes((Resolve-Path $AppExe))
$magic = [Text.Encoding]::ASCII.GetBytes("LASTSNAPPAYLOAD1")
$len = [BitConverter]::GetBytes([uint64]$app.Length)
$out = New-Object byte[] ($setup.Length + $app.Length + 24)
[Array]::Copy($setup, 0, $out, 0, $setup.Length)
[Array]::Copy($app, 0, $out, $setup.Length, $app.Length)
[Array]::Copy($len, 0, $out, $setup.Length + $app.Length, 8)
[Array]::Copy($magic, 0, $out, $setup.Length + $app.Length + 8, 16)
$outDir = Split-Path -Parent $OutExe
if ($outDir -and -not (Test-Path $outDir)) { New-Item -ItemType Directory -Path $outDir | Out-Null }
[IO.File]::WriteAllBytes($OutExe, $out)
$hash = (Get-FileHash -Algorithm SHA256 $OutExe).Hash.ToLower()
Write-Host ("Packed {0}  ({1:N2} MB)  sha256={2}" -f $OutExe, ($out.Length / 1MB), $hash)
