param([int]$RootPid, [int]$Seconds = 6)
# CPU use of an application and every process below it (the WebView2 helpers), as a share of one logical core and of the whole machine
function Tree($id) {
  $all = Get-CimInstance Win32_Process
  $ids = @($id); $queue = @($id)
  while ($queue.Count) {
    $next = @()
    foreach ($q in $queue) { foreach ($c in ($all | Where-Object { $_.ParentProcessId -eq $q })) { $ids += $c.ProcessId; $next += $c.ProcessId } }
    $queue = $next
  }
  $ids
}
function Cpu($ids) {
  $t = 0.0
  foreach ($i in $ids) { $p = Get-Process -Id $i -ErrorAction SilentlyContinue; if ($p) { $t += $p.TotalProcessorTime.TotalSeconds } }
  $t
}
$ids = Tree $RootPid
$a = Cpu $ids; $sw = [Diagnostics.Stopwatch]::StartNew()
Start-Sleep -Seconds $Seconds
$b = Cpu $ids; $wall = $sw.Elapsed.TotalSeconds
$cores = (Get-CimInstance Win32_ComputerSystem).NumberOfLogicalProcessors
$core = 100 * ($b - $a) / $wall
"{0:N1}% of one core, {1:N1}% of the machine ({2} logical cores), {3} processes" -f $core, ($core / $cores), $cores, $ids.Count
