// armRegionName values offered in pickers. Any other region can be typed in.
export const REGIONS: { id: string; name: string }[] = [
  { id: 'eastus', name: 'East US' },
  { id: 'eastus2', name: 'East US 2' },
  { id: 'centralus', name: 'Central US' },
  { id: 'northcentralus', name: 'North Central US' },
  { id: 'southcentralus', name: 'South Central US' },
  { id: 'westcentralus', name: 'West Central US' },
  { id: 'westus', name: 'West US' },
  { id: 'westus2', name: 'West US 2' },
  { id: 'westus3', name: 'West US 3' },
  { id: 'canadacentral', name: 'Canada Central' },
  { id: 'canadaeast', name: 'Canada East' },
  { id: 'northeurope', name: 'North Europe' },
  { id: 'westeurope', name: 'West Europe' },
  { id: 'uksouth', name: 'UK South' }
];

export function regionName(id: string): string {
  return REGIONS.find((r) => r.id === id)?.name || id || 'Global';
}

export const SERVICE_SUGGESTIONS = [
  'Virtual Machines',
  'Storage',
  'Bandwidth',
  'Virtual Network',
  'Load Balancer',
  'NAT Gateway',
  'VPN Gateway',
  'Azure Bastion',
  'Azure Firewall',
  'Azure Front Door Service',
  'Azure DNS',
  'Azure DDOS Protection',
  'SQL Database',
  'Key Vault',
  'Log Analytics',
  'Azure Monitor',
  'Microsoft Defender for Cloud',
  'Azure App Configuration',
  'Backup',
  'Azure Communication Services'
];
