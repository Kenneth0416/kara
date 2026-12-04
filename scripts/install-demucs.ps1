# Installs demucs (AI vocal removal) for Kara on Windows, using the NVIDIA GPU (CUDA).
#
# Run in PowerShell (no admin needed):
#   powershell -ExecutionPolicy Bypass -File scripts\install-demucs.ps1
#
# It creates %USERPROFILE%\kara-demucs (about 5 GB with the CUDA build of PyTorch).
# Kara finds %USERPROFILE%\kara-demucs\Scripts\demucs.exe by itself; no restart needed.

$ErrorActionPreference = "Stop"
$venv = Join-Path $env:USERPROFILE "kara-demucs"

function Find-Python {
    foreach ($v in @("3.12", "3.11")) {
        try {
            $exe = & py "-$v" -c "import sys; print(sys.executable)" 2>$null
            if ($LASTEXITCODE -eq 0 -and $exe) { return $exe.Trim() }
        } catch {}
    }
    return $null
}

$python = Find-Python
if (-not $python) {
    Write-Host "Installing Python 3.12 with winget..."
    winget install -e --id Python.Python.3.12 --scope user --accept-package-agreements --accept-source-agreements
    $python = Find-Python
    if (-not $python) {
        Write-Host "Python was installed. Close this window, open a new PowerShell, and run this script again."
        exit 1
    }
}
Write-Host "Python: $python"

if (-not (Test-Path (Join-Path $venv "Scripts\python.exe"))) {
    & $python -m venv $venv
}
$py = Join-Path $venv "Scripts\python.exe"
& $py -m pip install --upgrade pip

# PyTorch with CUDA. The RTX 40 series works with CUDA 12.x; needs a recent NVIDIA driver.
$ok = $false
foreach ($cu in @("cu128", "cu126")) {
    Write-Host "Installing PyTorch ($cu)..."
    & $py -m pip install torch --index-url "https://download.pytorch.org/whl/$cu"
    if ($LASTEXITCODE -eq 0) { $ok = $true; break }
}
if (-not $ok) { throw "PyTorch install failed" }

& $py -m pip install demucs soundfile
if ($LASTEXITCODE -ne 0) { throw "demucs install failed" }

Write-Host ""
& $py -c "import torch; print('GPU:', torch.cuda.get_device_name(0) if torch.cuda.is_available() else 'none (CPU only - update the NVIDIA driver)')"
& (Join-Path $venv "Scripts\demucs.exe") --help | Select-Object -First 1
Write-Host ""
Write-Host "Done. Kara's sound settings should now say demucs uses the graphics card."
Write-Host "The first run downloads the htdemucs_ft model (about 320 MB)."
