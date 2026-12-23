# PowerShell 5.1+ on Windows. Download the same release as the ship.
$ErrorActionPreference = 'Stop'
# The release of the ship's version: it has the kits a ship does not carry. The number is written by the build.
$release = 'https://github.com/Invariant0x/hornhoof/releases/download/v@VERSION@/hornhoof-@VERSION@'
$site = $args[0]
$joinArgs = $args[1..($args.Count - 1)]
# The registry names the machine's CPU. A process's own variables name the emulated one on an ARM Windows.
$machine = Get-ItemProperty -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment' -Name PROCESSOR_ARCHITECTURE -ErrorAction SilentlyContinue | ForEach-Object PROCESSOR_ARCHITECTURE
$arch = if ($machine) { $machine } elseif ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
$arch = $arch.ToLowerInvariant()
if ($arch -notin 'arm64','amd64') { throw 'Unsupported CPU.' }
$file = Join-Path ([IO.Path]::GetTempPath()) ("hornhoof-" + [guid]::NewGuid() + ".ps1")
$previous = $env:HORNHOOF_INSTANCE
try {
    # Windows PowerShell 5.1 of an older Windows does not offer TLS 1.2 by itself.
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $zip = $null
    try {
        Invoke-WebRequest -UseBasicParsing -Uri "$site/kits/windows-$arch/hornhoof.ps1" -OutFile $file
    } catch {
        if (-not ($_.Exception.Response -and [int]$_.Exception.Response.StatusCode -eq 404)) { throw }
        $zip = "$release-windows-$arch.zip"
        try {
            Invoke-WebRequest -UseBasicParsing -Uri "$release-windows-$arch.ps1" -OutFile $file
        } catch {
            # Russian words as escapes: this file is read with whatever encoding the server's answer is taken for.
            throw ([regex]::Unescape('Hornhoof: \u0434\u043b\u044f \u044d\u0442\u043e\u0439 \u0441\u0438\u0441\u0442\u0435\u043c\u044b ({0}) \u043a\u043e\u043c\u043f\u043b\u0435\u043a\u0442\u0430 \u043f\u043e\u043a\u0430 \u043d\u0435\u0442 \u0438\u043b\u0438 GitHub \u043d\u0435 \u043e\u0442\u0432\u0435\u0447\u0430\u0435\u0442.') -f "windows-$arch")
        }
    }
    $env:HORNHOOF_INSTANCE = 'node-' + $joinArgs[2].Substring(0,16)
    $env:HORNHOOF_KIT_ORIGIN = $site
    $env:HORNHOOF_KIT_URL = $zip
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $file @joinArgs
    if ($LASTEXITCODE -ne 0) { throw "Hornhoof install failed ($LASTEXITCODE)." }
} finally {
    $env:HORNHOOF_INSTANCE = $previous
    $env:HORNHOOF_KIT_URL = $null
    Remove-Item -LiteralPath $file -Force -ErrorAction SilentlyContinue
}
