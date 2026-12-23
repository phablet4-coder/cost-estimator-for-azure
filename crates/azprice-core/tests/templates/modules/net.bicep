param location string
param env string

resource hub 'Microsoft.Network/virtualNetworks@2023-09-01' = {
  name: 'vnet-hub'
  location: location
  tags: { environment: env }
  properties: {
    addressSpace: { addressPrefixes: ['10.0.0.0/16'] }
  }
}

resource peer 'Microsoft.Network/virtualNetworks/virtualNetworkPeerings@2023-09-01' = {
  parent: hub
  name: 'hub-to-spoke'
  properties: {
    remoteVirtualNetwork: { id: resourceId('Microsoft.Network/virtualNetworks', 'vnet-spoke') }
  }
}

resource nat 'Microsoft.Network/natGateways@2023-09-01' = {
  name: 'nat-${env}'
  location: location
  tags: { environment: env }
  sku: { name: 'Standard' }
}
