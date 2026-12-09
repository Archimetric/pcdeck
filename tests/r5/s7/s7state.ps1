# pcdeck R5-T2 S-7a state snapshot (READ-ONLY). ASCII only (cp949 playbook).
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File s7state.ps1 [-SinceRecordId N]
# Prints addresses/MACs to the console only. Never paste raw output into repo docs.
param([long]$SinceRecordId = -1)
$ErrorActionPreference = 'SilentlyContinue'

function Sha([string]$s) {
  $sha = [System.Security.Cryptography.SHA256]::Create()
  $b = $sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($s))
  return ([BitConverter]::ToString($b) -replace '-', '').Substring(0, 16)
}

$rules = @(Get-NetFirewallRule)
$names = ($rules | ForEach-Object { $_.Name } | Sort-Object) -join "`n"
"FW_RULES count=$($rules.Count) namehash=$(Sha $names)"
foreach ($p in Get-NetFirewallProfile) {
  "FW_PROFILE $($p.Name) enabled=$($p.Enabled) defIn=$($p.DefaultInboundAction) notify=$($p.NotifyOnListen) allowLocalRules=$($p.AllowLocalFirewallRules) allowUnicastResp=$($p.AllowUnicastResponseToMulticast)"
}
foreach ($c in Get-NetConnectionProfile) {
  "NET_PROFILE if=$($c.InterfaceAlias) idx=$($c.InterfaceIndex) cat=$($c.NetworkCategory)"
}
foreach ($a in Get-NetAdapter -IncludeHidden) {
  if ($a.Status -ne 'Up') { continue }
  "ADAPTER idx=$($a.ifIndex) name=$($a.Name) desc=$($a.InterfaceDescription) type=$($a.InterfaceType) connPresent=$($a.ConnectorPresent) hw=$($a.HardwareInterface) virt=$($a.Virtual) media=$($a.MediaType) speed=$($a.LinkSpeed) mac=$($a.MacAddress)"
}
foreach ($i in Get-NetIPInterface -AddressFamily IPv4 -ConnectionState Connected) {
  "IPIF idx=$($i.ifIndex) alias=$($i.InterfaceAlias) metric=$($i.InterfaceMetric)"
}
foreach ($ip in Get-NetIPAddress -AddressFamily IPv4) {
  "IPV4 idx=$($ip.InterfaceIndex) alias=$($ip.InterfaceAlias) ip=$($ip.IPAddress)/$($ip.PrefixLength)"
}
$dyn = (netsh int ipv4 show dynamicport tcp) -join ' '
"DYNPORT_TCP $dyn"
$dynu = (netsh int ipv4 show dynamicport udp) -join ' '
"DYNPORT_UDP $dynu"
$exc = @(netsh int ipv4 show excludedportrange protocol=tcp | Where-Object { $_ -match '^\s*\d+\s+\d+' })
"EXCL_TCP ranges=$($exc.Count) :: " + (($exc | ForEach-Object { ($_ -replace '\s+', ' ').Trim() }) -join ' | ')
$excu = @(netsh int ipv4 show excludedportrange protocol=udp | Where-Object { $_ -match '^\s*\d+\s+\d+' })
"EXCL_UDP ranges=$($excu.Count) :: " + (($excu | ForEach-Object { ($_ -replace '\s+', ' ').Trim() }) -join ' | ')

$log = 'Microsoft-Windows-Windows Firewall With Advanced Security/Firewall'
$last = Get-WinEvent -LogName $log -MaxEvents 1
"FW_LOG lastRecordId=$($last.RecordId) lastTime=$($last.TimeCreated.ToString('s'))"
if ($SinceRecordId -ge 0) {
  $ev = @(Get-WinEvent -LogName $log -MaxEvents 400 | Where-Object { $_.RecordId -gt $SinceRecordId } | Sort-Object RecordId)
  "FW_LOG_NEW count=$($ev.Count)"
  foreach ($e in $ev) {
    $m = ($e.Message -replace '\s+', ' ')
    if ($m.Length -gt 400) { $m = $m.Substring(0, 400) }
    "FW_EVT rid=$($e.RecordId) id=$($e.Id) t=$($e.TimeCreated.ToString('s')) msg=$m"
  }
}
$procs = @(Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -match 's7probe' })
"S7PROBE_PROCS count=$($procs.Count)"
foreach ($p in $procs) { "  pid=$($p.ProcessId) cmd=$($p.CommandLine)" }
$dirs = @(Get-ChildItem -Path $env:TEMP -Directory -Filter 'pcdeck-s7-*')
"TEMP_S7_DIRS count=$($dirs.Count) names=" + (($dirs | ForEach-Object { $_.Name }) -join ',')
"C_FREE_GiB=" + [math]::Round((Get-PSDrive C).Free / 1GB, 1)
"WHOAMI_INTEGRITY=" + ((whoami /groups | Select-String 'Mandatory Label') -replace '\s+', ' ')
