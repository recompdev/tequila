# Compiles the light estimate's passes beside their source, after a change of estimate.hlsl.
# The test `the_programs_are_of_the_source` (../estimate/tests.rs) tells when that was forgotten.
param([string]$Dxc = $(if ($env:DXC) { $env:DXC } else { 'dxc' }))
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
foreach ($entry in 'keep', 'mean', 'place', 'gather', 'gather_more', 'raise', 'clear_air', 'reflect_light', 'bound_light', 'measured', 'view',
    'remember', 'surround', 'keep_depth', 'answer') {
    & $Dxc -nologo -HV 2018 -T cs_6_6 -E $entry -O3 -Qstrip_reflect -Fo "$here\$entry.dxil" "$here\estimate.hlsl"
    if ($LASTEXITCODE -ne 0) { throw "$entry does not compile" }
}
# The source these are of, whatever its line endings.
$text = [IO.File]::ReadAllText("$here\estimate.hlsl").Replace("`r`n", "`n")
$bytes = [Text.Encoding]::UTF8.GetBytes($text)
$a = 1; $b = 0
foreach ($byte in $bytes) { $a = ($a + $byte) % 65521; $b = ($b + $a) % 65521 }
[IO.File]::WriteAllText("$here\source.adler32", "$($bytes.Length) $a $b`n")
