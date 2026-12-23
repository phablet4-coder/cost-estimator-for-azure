// Test input for task 023: a Bicep file with a .bicepparam (crates/azprice-bicep/tests/task023.rs).
param location string = resourceGroup().location
param firewallTier string = 'Premium'
@secure()
param adminPassword string

resource fw 'Microsoft.Network/azureFirewalls@2023-09-01' = {
  name: 'fw-hub'
  location: location
  properties: {
    sku: { name: 'AZFW_VNet', tier: firewallTier }
  }
}

output passwordLength int = length(adminPassword)
