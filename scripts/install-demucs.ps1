# Installs demucs (AI vocal removal) for Kara on Windows.
#
# Run in PowerShell (no admin needed):
#   powershell -ExecutionPolicy Bypass -File scripts\install-demucs.ps1
#
# By default it installs the CPU build of PyTorch (about 1 GB in total), which is what a
# laptop with integrated graphics needs. Only if an NVIDIA GPU is found (nvidia-smi works)
# does it install the CUDA build instead (about 5 GB). Force one with -Cpu or -Cuda.
#
# It creates %USERPROFILE%\kara-demucs. Kara finds %USERPROFILE%\kara-demucs\Scripts\demucs.exe
# by itself; no restart needed.

param([switch]$Cpu, [switch]$Cuda)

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

$useCuda = $false
if ($Cuda) { $useCuda = $true }
elseif (-not $Cpu) {
    try {
        & nvidia-smi -L 2>$null | Out-Null
        if ($LASTEXITCODE -eq 0) { $useCuda = $true }
    } catch {}
}

if ($useCuda) {
    $ok = $false
    foreach ($cu in @("cu128", "cu126")) {
        Write-Host "NVIDIA GPU found. Installing PyTorch ($cu)..."
        & $py -m pip install torch --index-url "https://download.pytorch.org/whl/$cu"
        if ($LASTEXITCODE -eq 0) { $ok = $true; break }
    }
    if (-not $ok) { throw "PyTorch (CUDA) install failed. Try again with -Cpu." }
} else {
    Write-Host "No NVIDIA GPU. Installing the CPU build of PyTorch..."
    & $py -m pip install torch --index-url "https://download.pytorch.org/whl/cpu"
    if ($LASTEXITCODE -ne 0) { throw "PyTorch install failed" }
}

& $py -m pip install demucs soundfile
if ($LASTEXITCODE -ne 0) { throw "demucs install failed" }

Write-Host ""
& $py -c "import torch; print('Device:', torch.cuda.get_device_name(0) if torch.cuda.is_available() else 'CPU')"
& (Join-Path $venv "Scripts\demucs.exe") --help | Select-Object -First 1
Write-Host ""
Write-Host "Done. The first run downloads the htdemucs model (about 80 MB)."
