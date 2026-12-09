# R1-T6 UI Automation tree dump (AC-54). Read-only: walks the UIA tree of top-level windows of the given
# process ids and writes Name / ControlType / ClassName / AutomationId lines as UTF-8 (no BOM) to -Out.
# Windows PowerShell 5.1 + .NET UIAutomationClient only (inbox components, nothing is installed).
# ASCII-only on purpose (cp949 playbook: .ps1 parser breaks on non-ASCII without BOM).
param(
    [Parameter(Mandatory = $true)][string]$ProcessIds,
    [Parameter(Mandatory = $true)][string]$Out,
    [int]$MaxNodes = 4000,
    [int]$MaxDepth = 30
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

$pids = $ProcessIds.Split(',') | ForEach-Object { [int]$_.Trim() }
$sb = New-Object System.Text.StringBuilder
$script:count = 0
$walker = [System.Windows.Automation.TreeWalker]::RawViewWalker

function Dump-Node($el, $depth) {
    if ($script:count -ge $MaxNodes -or $depth -gt $MaxDepth) { return }
    $script:count++
    $c = $el.Current
    $line = ('{0}{1}|name={2}|class={3}|id={4}|offscreen={5}' -f (' ' * $depth), $c.ControlType.ProgrammaticName, $c.Name, $c.ClassName, $c.AutomationId, $c.IsOffscreen)
    [void]$sb.AppendLine($line)
    $child = $walker.GetFirstChild($el)
    while ($child -ne $null) {
        Dump-Node $child ($depth + 1)
        $child = $walker.GetNextSibling($child)
    }
}

$root = [System.Windows.Automation.AutomationElement]::RootElement
$tops = $root.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition)
$found = 0
foreach ($t in $tops) {
    try { $p = $t.Current.ProcessId } catch { continue }
    if ($pids -contains $p) {
        $found++
        [void]$sb.AppendLine(('=== top-level pid={0} class={1} name={2} offscreen={3}' -f $p, $t.Current.ClassName, $t.Current.Name, $t.Current.IsOffscreen))
        Dump-Node $t 0
    }
}
[void]$sb.AppendLine(('=== toplevel_windows_found={0} nodes={1}' -f $found, $script:count))
[System.IO.File]::WriteAllText($Out, $sb.ToString(), (New-Object System.Text.UTF8Encoding($false)))
