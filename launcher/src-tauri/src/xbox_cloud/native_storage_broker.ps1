# Own-user protected IPC. Native credentials stay inside the Xbox package process.
# Signs and sends only: GETs of this account's Title Hub history and of GTA VI's own Title Hub entry, and requests under
# GTA VI's Connected Storage for this account. Exits when Save Garage closes the pipe, or after a minute if nothing connects.
param([Parameter(Mandatory=$true)][ValidatePattern('^[^"\r\n]+$')][string]$Metadata,
      [Parameter(Mandatory=$true)][ValidatePattern('^XboxSaveTransfer-[0-9a-f]{32}$')][string]$PipeName,
      [Parameter(Mandatory=$true)][ValidatePattern('^[^"\r\n]+$')][string]$ReadyFile)
$ErrorActionPreference = 'Stop'
$state = [ordered]@{ ready = $false; complete = $false; source = 'Xbox-app-native-broker' }
# What a failure report needs (1.53.0, #160): how far the broker got, and the language mode, since a PC policy
# (AppLocker, WDAC) that puts scripts in Constrained Language Mode stops the broker while loading the Xbox app's library.
$state.languageMode = [string]$ExecutionContext.SessionState.LanguageMode
$state.stage = 'Start'
$requestStage = ''
$manager = $null
$pipe = $null
$client = $null
function Save-State { $script:state | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $ReadyFile -Encoding UTF8 }
# Architecture facts for a failure report (1.54.0: 0x800700C1 BadImageFormatException on Windows on ARM64): which
# processor this broker runs as, and which processor the Xbox app's sign-in library was built for. A pure ARM64 process
# cannot load an x64 or ARM64EC library, and an x64 process cannot load an ARM64 one; 0x800700C1 is that mismatch. Names
# no account. Every step is guarded: a report that can't be made must never hide the real error.
function Get-PeMachine([string]$path) {
    try {
        $fs = [IO.File]::Open($path, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::ReadWrite)
        try {
            $br = New-Object IO.BinaryReader($fs)
            if ($fs.Length -lt 64 -or $br.ReadUInt16() -ne 0x5A4D) { return $null }
            $fs.Position = 60
            $pe = $br.ReadInt32()
            if ($pe -lt 0 -or $pe + 6 -gt $fs.Length) { return $null }
            $fs.Position = $pe
            if ($br.ReadUInt32() -ne 0x4550) { return $null }
            return [int]$br.ReadUInt16()
        } finally { $fs.Dispose() }
    } catch { return $null }
}
function Get-MachineName($machine) {
    if ($null -eq $machine) { return 'unreadable' }
    $name = switch ([int]$machine) { 0x8664 { 'x64 or ARM64EC' } 0xAA64 { 'ARM64' } 0x14C { 'x86' } 0xA641 { 'ARM64EC' } 0x1C4 { 'ARM' } default { 'unknown' } }
    return ('{0} 0x{1:X4}' -f $name, [int]$machine)
}
function Get-ArchReport {
    $report = [ordered]@{}
    try { $report.process = [string][System.Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture } catch { $report.process = $(if ([Environment]::Is64BitProcess) { '64-bit' } else { '32-bit' }) }
    try { $report.os = [string][System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture } catch {}
    $report.env = [string]$env:PROCESSOR_ARCHITECTURE
    if ($env:PROCESSOR_ARCHITEW6432) { $report.envNative = [string]$env:PROCESSOR_ARCHITEW6432 }
    $report.powershell = [string]$PSVersionTable.PSVersion
    try { $report.clr = [string]$PSVersionTable.CLRVersion } catch {}
    try { $report.hostMachine = Get-MachineName (Get-PeMachine ([System.Diagnostics.Process]::GetCurrentProcess().MainModule.FileName)) } catch {}
    $files = @()
    try { if ($script:initType) { $dir = [IO.Path]::GetDirectoryName($script:initType.Assembly.Location)
        $files += @(Get-ChildItem -LiteralPath $dir -Filter 'Microsoft.GamePlatform*.dll' -ErrorAction Stop | ForEach-Object { $_.FullName }) } } catch {}
    try { foreach ($m in [System.Diagnostics.Process]::GetCurrentProcess().Modules) { if ($m.ModuleName -like 'Microsoft.GamePlatform*') { $files += $m.FileName } } } catch {}
    $report.libraries = @($files | Select-Object -Unique | Select-Object -First 6 | ForEach-Object { '{0}: {1}' -f [IO.Path]::GetFileName($_), (Get-MachineName (Get-PeMachine $_)) })
    return $report
}
# GTA VI's title (0x7952987A): every Xbox SCID ends in its title ID. The all-zero SCID is the sign-in session's, which
# reaches no storage at all.
$gta6ScidSuffix = '7952987a'
$zeroScid = '00000000-0000-0000-0000-000000000000'
function Test-BrokerUrl([string]$url) {
    # Raw checks first: [Uri] would quietly resolve '..' segments and decode escapes before any prefix comparison.
    if ($url -match '[\\#\s]') { return $false }
    $pathPart = $url.Split('?')[0]
    if ($pathPart -match '\.\.|%2e|%2f|%5c|%00' -or $pathPart.Substring([Math]::Min(8, $pathPart.Length)).Contains('//')) { return $false }
    $parsed = $null
    if (-not [Uri]::TryCreate($url, [UriKind]::Absolute, [ref]$parsed)) { return $false }
    return $parsed.Scheme -eq 'https' -and $parsed.IsDefaultPort -and [string]::IsNullOrEmpty($parsed.UserInfo)
}
function Await-Native($operation, $resultType) {
    $pending = $asTask.MakeGenericMethod($resultType).Invoke($null, @($operation))
    if (-not $pending.Wait(30000)) { throw 'Native authentication timed out' }
    return $pending.Result
}
function Get-Credentials([string]$method, [string]$url, [byte[]]$body, [bool]$forceRefresh) {
    $request = [Activator]::CreateInstance($requestType, [object[]]@($method, $url))
    $request.IgnoreTitleIdentity = $true
    if ($forceRefresh) {
        # Ask for a new token rather than the Xbox app's cached one, where this version of the library offers it.
        $refresh = $requestType.GetProperty('ForceRefresh')
        if ($null -ne $refresh -and $refresh.CanWrite) { $refresh.SetValue($request, $true, $null); $script:state.forceRefresh = $true }
    }
    if ($null -ne $body -and $body.Length -gt 0) {
        $buffer = [System.Runtime.InteropServices.WindowsRuntime.WindowsRuntimeBufferExtensions]::AsBuffer($body)
        $requestType.GetProperty('Body').SetValue($request, $buffer, $null)
    }
    # Credentials are generated natively for this method, URL and body; headers are sent below.
    return Await-Native ($user.GetTokenAndSignatureAsync($request)) $tokenType
}
# No redirects, cookies or proxy; 30 s per request. Made again when Save Garage asks for a fresh connection (1.57.0).
function New-HttpClient {
    $handler = [System.Net.Http.HttpClientHandler]::new()
    $handler.AllowAutoRedirect = $false
    $handler.UseCookies = $false
    $handler.UseProxy = $false
    $made = [System.Net.Http.HttpClient]::new($handler)
    $made.Timeout = [TimeSpan]::FromSeconds(30)
    return $made
}
function Send-Native([string]$method, [string]$url, $headers, [byte[]]$body, [bool]$forceRefresh = $false) {
    $script:requestStage = 'GetNativeCredentials'
    $credentials = Get-Credentials $method $url $body $forceRefresh
    $message = New-Object System.Net.Http.HttpRequestMessage ([System.Net.Http.HttpMethod]::new($method)), $url
    try {
        if ($null -ne $body -and $body.Length -gt 0) { $message.Content = [System.Net.Http.ByteArrayContent]::new($body) }
        foreach ($property in $headers.PSObject.Properties) {
            $name = [string]$property.Name
            if ($name -in @('authorization', 'signature', 'host', 'content-length', 'cookie')) { continue }
            if ($name -eq 'content-type' -and $null -ne $message.Content) {
                $message.Content.Headers.ContentType = [System.Net.Http.Headers.MediaTypeHeaderValue]::Parse([string]$property.Value)
            } else { $null = $message.Headers.TryAddWithoutValidation($name, [string]$property.Value) }
        }
        $null = $message.Headers.TryAddWithoutValidation('Authorization', [string]$credentials.Token)
        if ($credentials.Signature) { $null = $message.Headers.TryAddWithoutValidation('Signature', [string]$credentials.Signature) }
        $script:requestStage = 'HttpSend'
        $response = $client.SendAsync($message).GetAwaiter().GetResult()
        try {
            $bytes = $response.Content.ReadAsByteArrayAsync().GetAwaiter().GetResult()
            $kept = @{}
            foreach ($header in $response.Headers) {
                if ($header.Key.ToLowerInvariant() -in @('etag', 'x-xbl-lock-ext', 'retry-after', 'x-err', 'x-ms-error-code', 'date', 'ms-cv')) {
                    $kept[$header.Key.ToLowerInvariant()] = $header.Value -join ','
                }
            }
            if ($response.Content.Headers.ContentType) { $kept['content-type'] = [string]$response.Content.Headers.ContentType }
            return @{ status = [int]$response.StatusCode; headers = $kept; body_base64 = [Convert]::ToBase64String($bytes) }
        } finally { $response.Dispose() }
    } finally { $message.Dispose() }
}
# The first signed request: Xbox Live has to accept the Xbox app's sign-in for this account. A refused one (401, 403) is
# asked again with a new token, a busy service (429, 5xx) or a dropped connection after a pause, all within ~25 s so
# Save Garage's wait for the broker still covers it. The status and Xbox's own error number (x-err) go into the state
# file, so a report says which it was (#160: only "Native server profile verification failed" was known).
function Confirm-ServerProfile([string]$url) {
    $headers = [pscustomobject]@{ 'x-xbl-contract-version' = '2' }
    $clock = [Diagnostics.Stopwatch]::StartNew()
    for ($attempt = 1; $attempt -le 3; $attempt++) {
        $script:state.profileAttempts = $attempt
        $refresh = $attempt -gt 1 -and $script:state.profileStatus -in @(401, 403)
        try {
            $reply = Send-Native 'GET' $url $headers $null $refresh
        } catch {
            # A token the Xbox app wouldn't give (GetNativeCredentials) keeps its own error; a failed send is retried.
            if ($script:requestStage -ne 'HttpSend' -or $attempt -eq 3 -or $clock.Elapsed.TotalSeconds -gt 25) { throw }
            Start-Sleep -Seconds (2 * $attempt)
            continue
        }
        $script:state.profileStatus = [int]$reply.status
        $xerr = [string]$reply.headers['x-err']
        if ($xerr -match '^-?[0-9]{1,12}$|^0x[0-9A-Fa-f]{1,8}$') { $script:state.profileXErr = $xerr }
        if ($reply.status -eq 200) { return $reply }
        $busy = $reply.status -eq 429 -or $reply.status -ge 500
        # A redirect or any other refusal won't change on a second try.
        if (-not ($busy -or $reply.status -in @(401, 403)) -or $attempt -eq 3) { break }
        $wait = 2 * $attempt
        $after = 0
        if ($busy -and [int]::TryParse([string]$reply.headers['retry-after'], [ref]$after)) { $wait = [Math]::Min([Math]::Max($after, 1), 8) }
        if ($clock.Elapsed.TotalSeconds + $wait -gt 25) { break }
        Start-Sleep -Seconds $wait
    }
    throw 'Native server profile verification failed'
}
try {
    $target = Get-Content -LiteralPath $Metadata -Raw | ConvertFrom-Json
    $scid = ([string]$target.scid).ToLowerInvariant()
    if ($scid -notmatch '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$') { throw 'Invalid SCID' }
    if ($scid -ne $zeroScid -and -not $scid.EndsWith($gta6ScidSuffix)) { throw 'Only GTA VI cloud storage is permitted' }
    if ($target.xuid -and [string]$target.xuid -notmatch '^[0-9]{1,20}$') { throw 'Invalid XUID' }
    $target.scid = $scid
    $state.stage = 'LoadXboxApp'
    Add-Type -AssemblyName System.Runtime.WindowsRuntime
    Add-Type -AssemblyName System.Net.Http
    $initType = [Type]::GetType('Microsoft.GamePlatform.Services.Identity.XboxAuthInitializationArgs, Microsoft.GamePlatform.Services, ContentType=WindowsRuntime', $true)
    $managerType = [Type]::GetType('Microsoft.GamePlatform.Services.Identity.XboxAuthManager, Microsoft.GamePlatform.Services, ContentType=WindowsRuntime', $true)
    $userType = [Type]::GetType('Microsoft.GamePlatform.Services.Identity.User, Microsoft.GamePlatform.Services, ContentType=WindowsRuntime', $true)
    $requestType = [Type]::GetType('Microsoft.GamePlatform.Services.Identity.TokenRequest, Microsoft.GamePlatform.Services, ContentType=WindowsRuntime', $true)
    $tokenType = [Type]::GetType('Microsoft.GamePlatform.Services.Identity.TokenRequestResult, Microsoft.GamePlatform.Services, ContentType=WindowsRuntime', $true)
    $asTask = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.IsGenericMethod -and $_.GetGenericArguments().Count -eq 1 -and $_.GetParameters().Count -eq 1 } | Select-Object -First 1
    $init = [Activator]::CreateInstance($initType, [object[]]@('000000004424da1f', [uint32]704208617))
    $manager = [Activator]::CreateInstance($managerType, [object[]]@($init))
    $state.stage = 'SignIn'
    $user = Await-Native ($manager.TryAddDefaultUserSilentlyAsync()) $userType
    if ($null -eq $user -or -not [string]$user.XuidStr) { throw 'No Xbox app account is signed in' }
    if ($target.xuid -and [string]$user.XuidStr -ne [string]$target.xuid) { throw 'Selected Xbox app account mismatch' }
    $target.xuid = [string]$user.XuidStr
    $client = New-HttpClient
    $state.stage = 'ProfileCheck'
    $profile = Confirm-ServerProfile 'https://profile.xboxlive.com/users/me/profile/settings?settings=Gamertag'
    $profileJson = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($profile.body_base64)) | ConvertFrom-Json
    if ([string]$profileJson.profileUsers[0].id -ne [string]$target.xuid) { throw 'Native profile identity mismatch' }
    $state.stage = 'Pipe'
    $storagePrefix = 'https://titlestorage.xboxlive.com/connectedstorage/users/xuid(' + $target.xuid + ')/scids/' + $target.scid
    $titlePrefix = 'https://titlehub.xboxlive.com/users/xuid(' + $target.xuid + ')/titles/titlehistory/'
    # 1.57.0: GTA VI's own Title Hub entry (title ID 2035456122 = 0x7952987A), for an account whose history doesn't list it
    $titleLookup = 'https://titlehub.xboxlive.com/users/xuid(' + $target.xuid + ')/titles/titleid(2035456122)/'
    $security = [System.IO.Pipes.PipeSecurity]::new()
    $ownerSid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User
    $security.SetAccessRuleProtection($true, $false)
    $rule = [System.IO.Pipes.PipeAccessRule]::new($ownerSid, [System.IO.Pipes.PipeAccessRights]::FullControl, [System.Security.AccessControl.AccessControlType]::Allow)
    $security.AddAccessRule($rule)
    $pipe = [System.IO.Pipes.NamedPipeServerStream]::new($PipeName, [System.IO.Pipes.PipeDirection]::InOut, 1, [System.IO.Pipes.PipeTransmissionMode]::Byte, [System.IO.Pipes.PipeOptions]::Asynchronous, 65536, 65536, $security)
    $state.ready = $true
    $state.xuid = [string]$target.xuid
    $state.gamertag = [string]$user.Gamertag
    $state.server_profile_verified = $true
    # 1.57.0 (#264): this process's id and whether it runs elevated, so a link that stops later can say whether the broker
    # ended itself (this file, complete) or its process was ended without a word. Names no account.
    $state.pid = [int]$PID
    try { $state.elevated = [bool](New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator) } catch {}
    Save-State
    # Never wait forever: if Save Garage stopped before connecting, stop too.
    $connecting = $pipe.WaitForConnectionAsync()
    if (-not $connecting.Wait(60000)) { throw 'Save Garage did not connect to the broker' }
    $reader = [IO.StreamReader]::new($pipe, [Text.UTF8Encoding]::new($false), $false, 65536, $true)
    $writer = [IO.StreamWriter]::new($pipe, [Text.UTF8Encoding]::new($false), 65536, $true)
    $writer.AutoFlush = $true
    while ($pipe.IsConnected) {
        $line = $reader.ReadLine()
        if ($null -eq $line) { break }
        $command = $line | ConvertFrom-Json
        if ($command.command -eq 'close') { $writer.WriteLine('{"closed":true}'); break }
        try {
            $url = [string]$command.url
            $method = ([string]$command.method).ToUpperInvariant()
            if (-not (Test-BrokerUrl $url)) { throw 'Broker target outside confirmed account/title' }
            $isDiscovery = $method -eq 'GET' -and ($url.StartsWith($titlePrefix, [StringComparison]::Ordinal) -or $url.StartsWith($titleLookup, [StringComparison]::Ordinal))
            $isStorage = $scid -ne $zeroScid -and ($url -eq $storagePrefix -or $url.StartsWith($storagePrefix + '/', [StringComparison]::Ordinal) -or $url.StartsWith($storagePrefix + '?', [StringComparison]::Ordinal))
            if (-not ($isDiscovery -or $isStorage)) { throw 'Broker target outside confirmed account/title' }
            if ($method -notin @('GET', 'POST', 'PUT', 'DELETE')) { throw 'Unsupported broker HTTP method' }
            if ($method -eq 'DELETE' -and -not $url.StartsWith($storagePrefix + '/lock?', [StringComparison]::Ordinal)) { throw 'Only lock release DELETE is permitted' }
            $body = [Convert]::FromBase64String([string]$command.body_base64)
            # 1.57.0 (#264): the request before this one lost its connection, so none of the old ones is used again
            if ($command.fresh_connection -eq $true) {
                $old = $client
                $client = New-HttpClient
                try { $old.Dispose() } catch {}
            }
            # ... or Xbox Live said the sign-in ran out (401), or the Xbox app gave none: ask it for a new token
            $reply = Send-Native $method $url $command.headers $body ($command.force_refresh -eq $true)
        } catch {
            $deep = $_.Exception
            while ($null -ne $deep.InnerException) { $deep = $deep.InnerException }
            $safeMessage = [string]$deep.Message
            $safeMessage = [regex]::Replace($safeMessage, 'https?://\S+|eyJ[A-Za-z0-9_.-]+|[A-Za-z0-9_+/=-]{48,}', '[redacted]')
            if ($safeMessage.Length -gt 240) { $safeMessage = $safeMessage.Substring(0, 240) }
            $reply = @{ native_error = $deep.GetType().FullName; hresult = ('0x{0:X8}' -f ($deep.HResult -band 0xffffffffL)); stage = $script:requestStage; diagnostic = $safeMessage }
            # How the connection failed, in numbers and names that read the same in any Windows language (1.57.0):
            # WebException.Status and the socket error number, from anywhere in the chain
            for ($e = $_.Exception; $null -ne $e; $e = $e.InnerException) {
                if ($e -is [System.Net.WebException] -and -not $reply.web_status) { $reply.web_status = [string]$e.Status }
                if ($e -is [System.Net.Sockets.SocketException] -and $null -eq $reply.socket_error) { $reply.socket_error = [int]$e.ErrorCode }
            }
        }
        $writer.WriteLine(($reply | ConvertTo-Json -Depth 8 -Compress))
    }
} catch {
    $deep = $_.Exception
    while ($null -ne $deep.InnerException) { $deep = $deep.InnerException }
    $state.errorType = $deep.GetType().FullName
    $state.hresult = ('0x{0:X8}' -f ($deep.HResult -band 0xffffffffL))
    $state.errorLine = $_.InvocationInfo.ScriptLineNumber
    try { $state.arch = Get-ArchReport } catch {}
    if ($state.stage -eq 'ProfileCheck' -and $script:requestStage) { $state.requestStage = $script:requestStage }
    # Only this script's own reasons are copied (they name no account), so Save Garage can say what to do.
    $knownReasons = @('No Xbox app account is signed in', 'Native server profile verification failed', 'Selected Xbox app account mismatch',
                      'Native profile identity mismatch', 'Native authentication timed out')
    if ($knownReasons -contains [string]$deep.Message) { $state.reason = [string]$deep.Message }
} finally {
    if ($null -ne $pipe) { $pipe.Dispose() }
    if ($null -ne $client) { $client.Dispose() }
    if ($null -ne $manager) { try { $manager.Dispose() } catch {} }
    $state.complete = $true
    try { Save-State } catch {}   # Save Garage may already have removed the session folder
}
