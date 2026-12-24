# Get started

These instructions tell you how to install the application from the source code and how to make your first estimate.

## Before you start

You must have:

- A computer with Windows 11.
- An internet connection.
- Permission to install software.

## 1. Install the tools

1. Open PowerShell.
2. Install the tools with these commands:

   ```powershell
   winget install --id Git.Git -e
   winget install --id OpenJS.NodeJS.LTS -e
   winget install --id Rustlang.Rustup -e
   winget install --id Microsoft.VisualStudio.2022.BuildTools -e
   winget install --id Microsoft.Bicep -e
   ```

3. Open the Visual Studio Installer.
4. Select **Modify** for Build Tools.
5. Select **Desktop development with C++** and install it.
6. Close PowerShell. Then open it again.

Rust must be version 1.100 or higher. To get the latest version, do `rustup update`.

## 2. Get the source code

```powershell
git clone https://github.com/phablet4-coder/cost-estimator-for-azure.git
cd cost-estimator-for-azure
```

## 3. Start the application

```powershell
cd apps/azure-pricing
npm install
npm run tauri dev
```

The first start can continue for some minutes. Then the application window opens.

## 4. Make your first estimate

1. Select **Saved Estimates**.
2. Select **Import JSON**.
3. Open the file `docs/examples/sample-hub-spoke.json`.
4. Select **Estimate** to see the monthly cost.
5. Open a row to see its meters and prices.
6. Select **Network Diagram** to see the design.
7. To get an editable file of the diagram, select **Export Visio**. Visio is necessary only to edit the file.

## 5. Use your own design

If you do not have a design, do these steps:

1. Select **Help**.
2. Download the standard intake template.
3. Give the template to an AI assistant. The assistant gets the data from you and writes the design.
4. Select **Import Design**. Then open the design.

The application can read this design without an AI model.

## 6. Set up an AI model (optional)

An AI model is necessary only for a design in free text.

1. Select **AI Setup**.
2. Select a provider.
3. If an API key is necessary, type the key.
4. Select a model and save the settings.

A cloud provider receives your design data and can charge you. First, the application gets your approval. Do not send data that you must not share.

For a local model, install LM Studio or Ollama. Then load a model and start its server.

## 7. Make an installer (optional)

From the folder `apps/azure-pricing`, do this command:

```powershell
npm run tauri build
```

The installers are in `src-tauri/target/release/bundle`. They do not have a code signature. Thus, Windows can show a message about an unknown publisher.

## Problems

| Problem | Solution |
| --- | --- |
| PowerShell does not find `npm` or `cargo` | Close PowerShell. Then open it again. |
| The build stops with a `link.exe` error | Install **Desktop development with C++**. |
| A price line shows an error | Examine the region and the SKU of the resource. |
| The price requests are too slow | Wait. The API limits the number of requests. |
| The Bicep build is not validated | Install the Bicep CLI. Then start the application again. |
