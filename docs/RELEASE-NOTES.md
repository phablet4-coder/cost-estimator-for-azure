# Release notes

## 0.2.1 (2026-12-24)

### Changes

- The line between two peered virtual networks is straight where the two boxes are level.
- The name of a virtual network stays on one line in Visio.
- Each Visio page is set to print on one sheet.

### Limits

- The limits of 0.2.0 apply.

## 0.2.0 (2026-12-24)

### Changes

- The network diagram shows Azure icons, virtual networks, subnets and connections.
- Select **Export Visio** to get a file that you can edit. It has one page for each environment.
- **PNG** and **SVG** give a picture of the same diagram.
- A call to an AI server on your computer does not use the system proxy.
- An imported Bicep file can use public registry modules only. The application refuses private modules and template specs.
- The application examines a `.json` file in a folder if the file is not valid JSON.
- A very large or damaged template does not stop the application. There is a limit of 800 copies in one loop and 5000 resources.
- The follow-up intake file and the Markdown export show imported text as plain text.
- A CSV cell contains one line.

### Limits

- The diagram does not show availability zones. It does not show what a private endpoint connects to.
- A folder import can follow a Windows junction out of the folder. Open only folders that you trust.
- An installer that you make does not have a code signature.

## 0.1.1 (2026-12-23)

The first public release.
