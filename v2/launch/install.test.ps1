# Exercise the Windows argument dispatcher without touching Docker or the registry.
$ErrorActionPreference = 'Stop'
$template = Get-Content -LiteralPath "$PSScriptRoot/install.ps1.in" -Raw
$source = $template.Replace('@WINDOWS_HELPERS@', 'throw "Reached Docker setup"').Replace('@WINDOWS_SETUP@', '')
$entry = [scriptblock]::Create($source)
function Test-Entry([bool]$Help, [string[]]$Words) {
  $setup = $false
  try {
    & $entry @Words 6>$null
  } catch {
    if ($_.Exception.Message -ne 'Reached Docker setup') { throw }
    $setup = $true
  }
  if ($setup -eq $Help) { throw "Wrong help dispatch for [$Words]" }
}
Test-Entry $false @('create','help','50')
Test-Entry $false @('open','help')
Test-Entry $false @('list')
Test-Entry $false @()
Test-Entry $true @('help')
Test-Entry $true @('--help')
Test-Entry $true @('-h')
