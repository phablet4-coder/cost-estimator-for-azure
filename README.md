# Cost Estimator for Azure

Cost Estimator for Azure is a desktop application for Windows. It reads an Azure design and calculates the monthly cost.

This project has no connection with Microsoft. Read [NOTICE.md](./NOTICE.md).

## Functions

- Import a design from text, Markdown, JSON, an ARM template or a Bicep file.
- Get the prices from the Azure Retail Prices API.
- See each meter and its price for each resource.
- See a network diagram of the design with Azure icons.
- Export the diagram as a Visio, PNG or SVG file.
- Save estimates and compare two estimates.
- Make Bicep files from an estimate.

## Screenshots

The estimate shows the meters, the prices and the monthly total.

![Estimate page with a monthly total and the meters of a sample VM scale set](docs/screenshots/01-estimate.png)

The network diagram shows the production hub and spoke design.

![Network diagram with two Azure regions and global services](docs/screenshots/02-network-diagram.png)

The Import Design page with the sample file loaded.

![Import Design page with the text of the sample JSON file](docs/screenshots/03-import-design.png)

The Compare page shows two sample estimates.

![Compare page with two monthly totals and the difference](docs/screenshots/04-compare.png)

The Bicep Builder shows the files that it makes.

![Bicep files made from the sample estimate](docs/screenshots/05-bicep-builder.png)

## Limits

- The prices are the public prices in USD.
- The estimate does not include negotiated discounts, taxes or credits.
- An estimate is not a quotation. Compare important values with the official Azure Pricing Calculator.
- Examine the Bicep files before you deploy them. A deployment can cause charges.

## Start

Read [docs/GETTING-STARTED.md](./docs/GETTING-STARTED.md).

For the changes in each version, read [docs/RELEASE-NOTES.md](./docs/RELEASE-NOTES.md).

## AI models

An AI model is optional. It reads a design in free text. It does not calculate prices.

You can use a local model or a cloud provider. Before the application sends design data to a cloud provider, it gets your approval. It keeps API keys in Windows Credential Manager.

## Folders

| Folder | Contents |
| --- | --- |
| `apps/azure-pricing` | The desktop application (Tauri, React and Tabler) |
| `crates/azprice-core` | The price cache and the code that calculates costs |
| `crates/azprice-bicep` | The Bicep generator |
| `crates/azprice-ai` | The settings and the approval rules for AI providers |
| `docs` | The instructions and a sample estimate |

## Tests

Start Docker Desktop. Then, from the folder of the repository, do this command:

```powershell
docker compose run --rm core cargo test --workspace --locked
```

For the first test, an internet connection is necessary.

## License

The code has the [MIT License](./LICENSE). Other parts have their own licenses. Read [NOTICE.md](./NOTICE.md).
