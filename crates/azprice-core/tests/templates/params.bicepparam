using './some/other/path/params.bicep'

param firewallTier = 'Standard'
param adminPassword = readEnvironmentVariable('AZPRICE_TEST_SECRET')
