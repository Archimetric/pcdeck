# pcdeck R5-T2 S-7a: Get-NetNeighbor state x N with latency (READ-ONLY). ASCII only.
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File s7neighbor.ps1 -Ip <addr> -IfIndex <n> [-Count 10]
# Prints state and latency only (no MAC values).
param([Parameter(Mandatory = $true)][string]$Ip, [Parameter(Mandatory = $true)][int]$IfIndex, [int]$Count = 10)
$lat = @()
for ($i = 0; $i -lt $Count; $i++) {
  $sw = [System.Diagnostics.Stopwatch]::StartNew()
  $n = Get-NetNeighbor -IPAddress $Ip -InterfaceIndex $IfIndex -ErrorAction SilentlyContinue
  $sw.Stop()
  $ms = [math]::Round($sw.Elapsed.TotalMilliseconds, 2)
  $lat += $ms
  $st = if ($n) { $n.State } else { 'none' }
  "NBR seq=$i state=$st ms=$ms"
  Start-Sleep -Milliseconds 500
}
$s = $lat | Sort-Object
"NBR_SUMMARY n=$Count min=$($s[0]) p50=$($s[[int][math]::Floor(($Count - 1) / 2)]) max=$($s[-1])"
