param([long]$Widget,[int]$WindowProcess,[string]$Base)
if ((Split-Path $Base -Leaf) -notlike 'LumaDeck-test-*' -or !(Test-Path -LiteralPath "$Base\LumaDeck.data\ai-fixture\.local\bin\agy.exe")){throw "Not a test copy"}
Set-Location -LiteralPath $Base
function Write-Evidence([string]$message){Add-Content -LiteralPath "$Base\ai-ui.log" -Value $message -Encoding UTF8}
try {
$ErrorActionPreference="Stop"
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
function Get-LumaField([string]$key,[bool]$waitEnable=$false){
 $until=(Get-Date).AddSeconds(14)
 do {
  $prop=[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::AutomationIdProperty,$key)
  $ctrl=$win.FindFirst([System.Windows.Automation.TreeScope]::Descendants,$prop)
  if($ctrl -and (!$waitEnable -or $ctrl.Current.IsEnabled)){return $ctrl}
  Start-Sleep -Milliseconds 150
 }while((Get-Date) -lt $until)
 throw "Missing control $key"
}
function Invoke-LumaField([string]$key){
 $button=Get-LumaField $key $true
 $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
 Start-Sleep -Milliseconds 500
}
function Test-LumaFields {
 $null=Get-LumaField "ai_refresh" $true
 foreach($id in @("codex","antigravity","deepseek","gemini")){
   $switch=Get-LumaField ("ai_toggle_"+$id)
   $connect=Get-LumaField ("ai_connect_"+$id)
   $test=Get-LumaField ("ai_test_"+$id)
   $state=$switch.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Current.ToggleState
   $bbox=$test.Current.BoundingRectangle
   "$id : $($connect.Current.Name) available=$($connect.Current.IsEnabled) switch=$state test=$($test.Current.IsEnabled) viewport=$(!$test.Current.IsOffscreen) location=$($bbox.X),$($bbox.Y)"
 }
}

$win=[System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$Widget)
if (!$win -or $win.Current.ProcessId -ne $WindowProcess -or (Get-Process -Id $WindowProcess).Path -ne "$Base\Island\LumaIsland.exe"){throw "not fixture"}
Invoke-LumaField nav_12
Test-LumaFields | ForEach-Object { Write-Evidence $_ }
if ((Get-LumaField 'ai_toggle_deepseek').Current.IsEnabled -or !(Get-LumaField 'ai_all').Current.IsEnabled -or (Get-LumaField 'ai_toggle_gemini').Current.IsEnabled){throw "Not an isolated fixture"}
Invoke-LumaField 'ai_all'
$null=Get-LumaField 'ai_refresh' $true
Test-LumaFields | ForEach-Object { Write-Evidence $_ }
if (!(Test-Path '.\LumaDeck.data\ai-fixture\.codex\hooks.json') -or !(Test-Path '.\LumaDeck.data\ai-fixture\.gemini\config\hooks.json')){ throw "missing hooks" }
$toggle=Get-LumaField "ai_toggle_codex" $true
$toggle.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
Start-Sleep -Milliseconds 500
$null=Get-LumaField 'ai_refresh' $true
if ((Get-Content '.\LumaDeck.data\ai-reminders.json' -Raw | ConvertFrom-Json).disabled -notcontains 'codex'){throw "switch"}
Invoke-LumaField 'ai_test_codex'
$submit=Get-LumaField 'ai_feedback'
Write-Evidence $submit.Current.Name
if (!$submit.Current.Name.StartsWith("已发送")){throw "preview"}
Invoke-LumaField 'ai_connect_antigravity'
$null=Get-LumaField 'ai_refresh' $true
if ((Get-Content '.\LumaDeck.data\ai-reminders.json' -Raw | ConvertFrom-Json).disconnected -notcontains 'antigravity'){throw "remove"}
Invoke-LumaField 'ai_refresh'
Test-LumaFields | ForEach-Object {Write-Evidence $_}
if (!(Get-LumaField 'ai_backups').Current.IsEnabled){throw 'backup'}
Write-Evidence "PASS: private WPF automation"
exit 0
} catch { Write-Evidence ("ERROR at "+$_.InvocationInfo.ScriptLineNumber+" "+$_.Exception.Message); exit 1 }
