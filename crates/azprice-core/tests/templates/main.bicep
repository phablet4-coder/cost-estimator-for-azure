// Test input for the template importer (tests/arm_import.rs): a local module (nested deployment),
// a for loop, and an AVM registry module (cached in the image's bicep-cache volume).
param location string = resourceGroup().location
param env string = 'Nonprod'

module net 'modules/net.bicep' = {
  name: 'net'
  params: {
    location: location
    env: env
  }
}

resource pips 'Microsoft.Network/publicIPAddresses@2023-09-01' = [for i in range(0, 2): {
  name: 'pip-${i}'
  location: location
  sku: { name: 'Standard' }
  properties: { publicIPAllocationMethod: 'Static', ddosSettings: { protectionMode: 'Enabled' } }
}]

module logs 'br/public:avm/res/operational-insights/workspace:0.16.2' = {
  name: 'logs'
  params: {
    name: 'log-test'
    location: location
    skuName: 'CapacityReservation'
    skuCapacityReservationLevel: 100
  }
}
