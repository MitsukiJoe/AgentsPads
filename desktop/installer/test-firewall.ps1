$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '..\crates\agentpad\src\firewall.ps1')

# No Windows policies are touched. Provide the same rule/filter objects that NetSecurity returns.
$script:Checks = 0
function Assert-State([string]$Actual, [string]$Expected) {
    if ($Actual -cne $Expected) { throw "Expected $Expected, got $Actual" }
    $script:Checks++
}
function New-ExampleRule {
    [pscustomobject]@{
        Name = $RuleName; DisplayName = $DisplayName; Group = $GroupName; Description = $Description
        Enabled = 'True'; Action = 'Allow'; Direction = 'Inbound'; Profile = 'Private'
        PolicyStoreSourceType = 'Local'; EdgeTraversalPolicy = 'Block'; PrimaryStatus = 'OK'
        LooseSourceMapping = $false; LocalOnlyMapping = $false
    }
}
function Get-NetFirewallPortFilter { $script:Port }
function Get-NetFirewallAddressFilter { $script:Address }
function Get-NetFirewallServiceFilter { [pscustomobject]@{ Service = 'Any' } }
function Get-NetFirewallInterfaceFilter { [pscustomobject]@{ InterfaceAlias = 'Any' } }
function Get-NetFirewallInterfaceTypeFilter { [pscustomobject]@{ InterfaceType = 'Any' } }
function Get-NetFirewallSecurityFilter {
    [pscustomobject]@{ Authentication = 'NotRequired'; Encryption = 'NotRequired'
        LocalUser = 'Any'; RemoteUser = 'Any'; RemoteMachine = 'Any'; OverrideBlockRules = $false }
}
$script:Port = [pscustomobject]@{ LocalPort = '9618'; Protocol = 'TCP'; RemotePort = 'Any'; DynamicTarget = 'Any' }
$script:Address = [pscustomobject]@{ LocalAddress = 'Any'; RemoteAddress = 'LocalSubnet' }
$owned = New-ExampleRule
Assert-State (Get-RuleKind $owned) 'owned'
foreach ($field in @('Name','Group','DisplayName','Description','Profile','PolicyStoreSourceType','EdgeTraversalPolicy','PrimaryStatus')) {
    $custom = New-ExampleRule
    $custom.$field = 'Modified'
    Assert-State (Get-RuleKind $custom) 'custom'
}
$block = New-ExampleRule
$block.Action = 'Block'
Assert-State (Get-RuleKind $block) 'block'
$script:Port.Protocol = 'UDP'
Assert-State (Get-RuleKind $block) 'custom'
$script:Port.Protocol = 'TCP'
$script:Port.LocalPort = '9600-9700'
Assert-State (Get-RuleKind $block) 'block'
Assert-State (Get-RuleKind $owned) 'custom'
$script:Port.LocalPort = '9618'
$script:Address.RemoteAddress = 'Any'
Assert-State (Get-RuleKind $owned) 'custom'
$legacy = New-ExampleRule
$legacy.Name = '{11111111-2222-3333-4444-555555555555}'
$legacy.DisplayName = 'AgentsPads'
$legacy.Group = $null
$legacy.Description = $null
$legacy.Profile = 'Any'
Assert-State (Get-RuleKind $legacy) 'legacy'
$legacy.Description = 'user rule'
Assert-State (Get-RuleKind $legacy) 'custom'
Assert-State (Get-RuleState @()) 'missing'
Assert-State (Get-RuleState @('legacy','legacy')) 'custom'
Assert-State (Get-RuleState @('owned','block')) 'block'
Assert-State (Get-RuleState @('owned','legacy')) 'legacy'
Assert-State (Get-RuleState @('owned','custom')) 'custom'
Assert-State (Get-RuleState @('owned')) 'ready'
Assert-State (Get-RuleState @('disabled')) 'disabled'

# Model the local and effective stores in memory. Never call a real mutating cmdlet.
$fixtureProgram = 'F:\Apps\AgentsPads\agentspads.exe'
function Read-ProgramRules([string]$Program, [string]$Store) {
    if ($Program -ne $fixtureProgram) { throw 'Unexpected program path' }
    if ($Store -eq 'ActiveStore' -and $script:DifferentPolicy) {
        [pscustomobject]@{ Kind = 'block'; Rule = $block }
    }
    foreach ($kind in $script:Kinds) {
        $rule = if ($kind -eq 'legacy') { $legacy } elseif ($kind -eq 'owned') { $owned } else { $custom }
        [pscustomobject]@{ Kind = $kind; Rule = $rule }
    }
}
function Get-NetFirewallProfile { [pscustomobject]@{ AllowLocalFirewallRules = 'True' } }
function New-NetFirewallRule {
    param($Name,$Group,$DisplayName,$Description,$Program,$Profile,$Direction,$LocalPort,$Protocol,$Action,$RemoteAddress,$Enabled,$PolicyStore)
    if ($Name -ne $RuleName -or $Group -ne $GroupName -or $Program -ne $fixtureProgram -or
        $Profile -ne 'Private' -or $RemoteAddress -ne 'LocalSubnet' -or $Protocol -ne 'TCP' -or
        $Direction -ne 'Inbound' -or $LocalPort -ne 9618 -or $Action -ne 'Allow' -or
        $PolicyStore -ne 'PersistentStore') { throw 'Unexpected rule scope' }
    $script:Operations += 'add'
    if (-not $script:RejectedByPolicy) { $script:Kinds += 'owned' }
}
function Remove-NetFirewallRule($InputObject) {
    if ($InputObject.Name -eq $RuleName) { $target = 'owned' }
    elseif ($InputObject.Name -eq $legacy.Name) { $target = 'legacy' }
    else { throw 'Attempt to delete an unrelated rule' }
    $script:Operations += "remove-$target"
    $script:Kinds = @($script:Kinds | Where-Object { $_ -ne $target })
}
function Enable-NetFirewallRule { $script:Operations += 'enable'; $script:Kinds = @('owned') }
function Assert-Operations([string[]]$InputKinds, [string]$Mode, [string]$Expected) {
    $script:Kinds = @($InputKinds)
    $script:Operations = @()
    Invoke-AgentsPadsFirewall $fixtureProgram $Mode | Out-Null
    Assert-State ($script:Operations -join ',') $Expected
}
Assert-Operations @() 'Install' 'add'
Assert-Operations @('legacy') 'Install' ''
Assert-Operations @('legacy') 'Repair' ''
Assert-Operations @('legacy') 'Restrict' 'add,remove-legacy'
Assert-Operations @('legacy','legacy') 'Restrict' ''
Assert-Operations @('legacy','custom') 'Restrict' ''
Assert-Operations @('disabled') 'Install' ''
Assert-Operations @('disabled') 'Repair' 'enable'
Assert-Operations @('block') 'Repair' ''
Assert-Operations @('owned','custom','block') 'Remove' 'remove-owned'
Assert-Operations @('legacy','custom','block') 'Remove' ''
Assert-Operations @('owned') 'Inspect' ''
$script:RejectedByPolicy = $true
Assert-Operations @('legacy') 'Restrict' 'add'
$script:DifferentPolicy = $true
Assert-Operations @() 'Repair' ''
"Passed $script:Checks firewall policy checks without modifying Windows rules."
