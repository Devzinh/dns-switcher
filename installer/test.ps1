# Installs, changes and removes DNS Switcher on this machine. Meant for CI.
param([Parameter(Mandatory)][string]$Setup)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'Refusing to run outside CI.' }

$Setup = (Resolve-Path $Setup).Path
$app = "$env:ProgramFiles\DNS Switcher"
$key = 'HKLM:\SOFTWARE\DNS Switcher'
$log = Join-Path $env:RUNNER_TEMP 'setup.log'

function Install([string[]]$Extra) {
  $p = Start-Process $Setup -ArgumentList (@('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=$log") + $Extra) -PassThru
  if (-not $p.WaitForExit(120000)) { Get-Content $log; throw "Setup hung: $Extra" }
  if ($p.ExitCode -ne 0) { Get-Content $log; throw "Setup exited with $($p.ExitCode): $Extra" }
  if ((Get-Service DnsSwitcher).Status -notin 'Running', 'StartPending') { throw "Service not running after: $Extra" }
}

function Assert-AutoUpdate([int]$Expected, [string]$Case) {
  $actual = (Get-ItemProperty $key).AutoUpdate
  if ($actual -ne $Expected) { throw "${Case}: AutoUpdate is $actual, expected $Expected" }
  "ok: $Case"
}

Install '/TASKS=""'
Assert-AutoUpdate 0 'fresh install with the option off'

Set-ItemProperty $key AutoUpdate 1
Install '/FROMSERVICE'
Assert-AutoUpdate 1 'update keeps the option turned on in the tray'
Install @()
Assert-AutoUpdate 1 'silent reinstall keeps it too'

Install '/TASKS="autoupdate"'
Assert-AutoUpdate 1 'explicit /TASKS turns it on'
Set-ItemProperty $key AutoUpdate 0
Install '/FROMSERVICE'
Assert-AutoUpdate 0 'update keeps the option turned off in the tray'

Start-Process "$app\unins000.exe" -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait
if (Test-Path $key) { throw 'Uninstall left the settings key' }
if (Test-Path "$app\dns_switcher.exe") { throw 'Uninstall left the app' }
'ok: uninstall'
