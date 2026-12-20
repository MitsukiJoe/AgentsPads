# Embedded into the EXE. Keep this script ASCII for Windows PowerShell 5.1.
# Program and IP are data, never PowerShell command text.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$WarningPreference = 'SilentlyContinue'
$RuleName = 'AgentsPads.Managed.Stable.8a6447ec-1931-4a22-8928-3d7809ce9bcd'
$GroupName = 'AgentsPads.Managed.Stable'
$DisplayName = 'AgentsPads (Private LAN)'
$Description = 'AgentsPads managed TCP 9618, private local subnet only (v1)'

function Test-ListeningPort($Ports) {
    foreach ($entry in $Ports) {
        if ($entry -in @('Any','9618')) { return $true }
        if ($entry -match '^(\d+)-(\d+)$' -and [int]$Matches[1] -le 9618 -and [int]$Matches[2] -ge 9618) { return $true }
    }
    return $false
}

function Get-RuleKind($Rule) {
    if ($Rule.Direction -ne 'Inbound') { return 'custom' }
    $port = Get-NetFirewallPortFilter -AssociatedNetFirewallRule $Rule
    if ($Rule.Action -eq 'Block' -and $Rule.Enabled -eq 'True' -and
        $port.Protocol -in @('TCP','6','Any') -and (Test-ListeningPort $port.LocalPort)) { return 'block' }
    if ($Rule.Action -ne 'Allow' -or $Rule.PolicyStoreSourceType -ne 'Local' -or
        $Rule.PrimaryStatus -ne 'OK' -or $Rule.EdgeTraversalPolicy -ne 'Block' -or
        $Rule.LooseSourceMapping -or $Rule.LocalOnlyMapping -or $Rule.Owner -or
        $Rule.Platform -or $Rule.PolicyAppId -or $Rule.RemoteDynamicKeywordAddresses -or
        $port.Protocol -ne 'TCP' -or ($port.LocalPort -join ',') -ne '9618' -or
        ($port.RemotePort -join ',') -ne 'Any' -or $port.DynamicTarget -ne 'Any') { return 'custom' }
    $address = Get-NetFirewallAddressFilter -AssociatedNetFirewallRule $Rule
    $security = Get-NetFirewallSecurityFilter -AssociatedNetFirewallRule $Rule
    if (($address.LocalAddress -join ',') -ne 'Any' -or
        (Get-NetFirewallServiceFilter -AssociatedNetFirewallRule $Rule).Service -ne 'Any' -or
        ((Get-NetFirewallInterfaceFilter -AssociatedNetFirewallRule $Rule).InterfaceAlias -join ',') -ne 'Any' -or
        (Get-NetFirewallInterfaceTypeFilter -AssociatedNetFirewallRule $Rule).InterfaceType -ne 'Any' -or
        $security.Authentication -ne 'NotRequired' -or $security.Encryption -ne 'NotRequired' -or
        $security.OverrideBlockRules -or $security.LocalUser -ne 'Any' -or
        $security.RemoteUser -ne 'Any' -or $security.RemoteMachine -ne 'Any') { return 'custom' }
    if ($Rule.Name -eq $RuleName -and $Rule.Group -ceq $GroupName -and
        $Rule.DisplayName -ceq $DisplayName -and $Rule.Description -ceq $Description -and
        $Rule.Profile -eq 'Private' -and ($address.RemoteAddress -join ',') -eq 'LocalSubnet') {
        if ($Rule.Enabled -eq 'True') { return 'owned' }
        if ($Rule.Enabled -eq 'False') { return 'disabled' }
    }
    # Older netsh rules have no ownership marker. Even an exact match requires explicit consent.
    if ($Rule.Name -match '^\{[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}\}$' -and
        $Rule.DisplayName -ceq 'AgentsPads' -and -not $Rule.Group -and -not $Rule.Description -and
        $Rule.Enabled -eq 'True' -and $Rule.Profile -eq 'Any' -and ($address.RemoteAddress -join ',') -eq 'Any') {
        return 'legacy'
    }
    return 'custom'
}

function Get-RuleState([string[]]$Kinds) {
    if ($Kinds -contains 'block') { return 'block' }
    if (-not $Kinds) { return 'missing' }
    if ($Kinds.Count -eq 1) {
        if ($Kinds[0] -eq 'owned') { return 'ready' }
        return $Kinds[0]
    }
    if ($Kinds.Count -eq 2 -and $Kinds -contains 'owned' -and $Kinds -contains 'legacy') { return 'legacy' }
    return 'custom'
}

function Read-ProgramRules([string]$Program, [string]$Store) {
    try {
        $apps = @(Get-NetFirewallApplicationFilter -PolicyStore $Store -Program $Program)
    } catch {
        if ($_.FullyQualifiedErrorId -eq 'CmdletizationQuery_NotFound_AppPath,Get-NetFirewallApplicationFilter') { return }
        throw
    }
    foreach ($app in $apps) {
        if ($app.Program -ne $Program) { continue }
        foreach ($rule in @(Get-NetFirewallRule -AssociatedNetFirewallApplicationFilter $app)) {
            if ($rule.Direction -ne 'Inbound' -and $rule.Name -ne $RuleName) { continue }
            $kind = if ($app.Package) { 'custom' } else { Get-RuleKind $rule }
            [pscustomobject]@{ Rule = $rule; Kind = $kind }
        }
    }
}

function Invoke-AgentsPadsFirewall([string]$Program, [ValidateSet('Inspect','Install','Repair','Restrict','Remove')][string]$Mode) {
    if (-not $Program -or -not [IO.Path]::IsPathRooted($Program)) { throw 'Invalid installation' }
    if ($Mode -eq 'Remove') {
        $owned = @(Read-ProgramRules $Program 'PersistentStore' | Where-Object { $_.Kind -in @('owned','disabled') })
        if ($owned.Count -eq 1) { Remove-NetFirewallRule -InputObject $owned[0].Rule -Confirm:$false }
        return 'removed'
    }
    $rules = @(Read-ProgramRules $Program 'ActiveStore')
    $state = Get-RuleState $rules.Kind
    $profile = Get-NetFirewallProfile -PolicyStore ActiveStore -Name Private
    if ($profile.AllowLocalFirewallRules -eq 'False') { return 'policy' }
    if ($Mode -eq 'Inspect') {
        if ($state -eq 'ready' -and $env:AGENTSPADS_FW_IP) {
            $nic = Get-NetIPAddress -IPAddress $env:AGENTSPADS_FW_IP -AddressFamily IPv4
            $network = Get-NetConnectionProfile -InterfaceIndex $nic.InterfaceIndex
            if ($network.NetworkCategory -ne 'Private') { return 'outside' }
        }
        return $state
    }
    # Local writes must match both the active policy and the persistent local store.
    $local = @(Read-ProgramRules $Program 'PersistentStore')
    if ((Get-RuleState $local.Kind) -ne $state) { return 'policy' }
    if ($Mode -eq 'Restrict' -and $state -ne 'legacy') { return $state }
    if ($Mode -ne 'Restrict' -and $state -eq 'legacy') { return $state }
    if ($Mode -eq 'Repair' -and $state -eq 'disabled') {
        Enable-NetFirewallRule -InputObject $local[0].Rule | Out-Null
    } elseif ($state -eq 'missing' -or ($state -eq 'legacy' -and $local.Count -eq 1)) {
        $options = @{
            Name = $RuleName; DisplayName = $DisplayName; Group = $GroupName; Description = $Description
            Program = $Program; Protocol = 'TCP'; LocalPort = 9618; Direction = 'Inbound'
            Action = 'Allow'; Profile = 'Private'; RemoteAddress = 'LocalSubnet'; Enabled = 'True'
            PolicyStore = 'PersistentStore'
        }
        New-NetFirewallRule @options | Out-Null
    }
    if ($Mode -eq 'Restrict') {
        # Verify the replacement before retiring only the exact legacy rule the user selected.
        $before = ($local | Where-Object Kind -eq 'legacy').Rule.Name
        $active = @(Read-ProgramRules $Program 'ActiveStore')
        $fresh = @(Read-ProgramRules $Program 'PersistentStore')
        $old = @($fresh | Where-Object Kind -eq 'legacy')
        if ($active.Count -ne 2 -or (Get-RuleState $active.Kind) -ne 'legacy' -or
            $fresh.Count -ne 2 -or (Get-RuleState $fresh.Kind) -ne 'legacy' -or
            $old.Count -ne 1 -or $old[0].Rule.Name -ne $before) { return 'custom' }
        Remove-NetFirewallRule -InputObject $old[0].Rule -Confirm:$false
    }
    return Get-RuleState @(Read-ProgramRules $Program 'ActiveStore' | ForEach-Object { $_.Kind })
}
