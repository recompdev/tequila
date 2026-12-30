# Starts native_storage_broker.ps1 inside the Xbox app's package, as the current user (it never asks for elevation).
# Save Garage passes two paths in its own data folder and a random pipe name; none may hold a quote, so the argument
# string below cannot be broken out of.
param([Parameter(Mandatory=$true)][ValidatePattern('^[^"\r\n]+$')][string]$Metadata,
      [Parameter(Mandatory=$true)][ValidatePattern('^[^"\r\n]+$')][string]$Output,
      [Parameter(Mandatory=$true)][ValidatePattern('^XboxSaveTransfer-[0-9a-f]{32}$')][string]$PipeName)
$ErrorActionPreference = 'Stop'
$brokerScript = Join-Path $PSScriptRoot 'native_storage_broker.ps1'
$brokerArguments = '-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File "' + $brokerScript + '" -Metadata "' + $Metadata + '" -PipeName "' + $PipeName + '" -ReadyFile "' + $Output + '"'
$powershell = Join-Path $env:SystemRoot 'System32/WindowsPowerShell/v1.0/powershell.exe'
try {
    Invoke-CommandInDesktopPackage -PackageFamilyName 'Microsoft.GamingApp_8wekyb3d8bbwe' -AppId 'Microsoft.Xbox.App' -Command $powershell -Args $brokerArguments -PreventBreakaway -ErrorAction Stop
} catch {
    # What Windows said, for Save Garage's Show details (GitHub #376): Save Garage reads it from the state file when this
    # launcher fails, however it was started. Only the error's own text, type and ids; the broker never started.
    $record = [ordered]@{
        launcherError = [string]$_.Exception.Message
        errorType = $_.Exception.GetType().FullName
        hresult = ('0x{0:X8}' -f $_.Exception.HResult)
        errorId = [string]$_.FullyQualifiedErrorId
    }
    try { [IO.File]::WriteAllText($Output, ($record | ConvertTo-Json -Compress), (New-Object Text.UTF8Encoding $false)) } catch { }
    throw
}
