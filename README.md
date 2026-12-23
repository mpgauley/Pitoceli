# Pitoceli

Pitoceli is a desktop spreadsheet for Python. It displays pandas DataFrames,
NumPy 2D arrays, and rectangular lists as worksheets in one persistent Python
session. The Python bar runs expressions and statements; editing a worksheet
cell writes the value back to its Python object.

## Install on Windows

Download the latest `Pitoceli-Setup-*.exe` from
[GitHub Releases](https://github.com/mpgauley/Pitoceli/releases/latest). The
per-user installer includes the application and its Python/pandas runtime, so
Rust and Python do not need to be installed separately.

## Run from source

Install Rust with rustup, Python 3.10 or later, and Visual Studio Build Tools
with the C++ workload, then run:

```powershell
.\setup.ps1
```

The script creates the project `.venv`, installs pandas and NumPy, and launches
the Rust desktop application. Alternatively, run `cargo run --release` after
installing the requirements into `.venv`.

To build the Windows installer locally, install Inno Setup 6 and run
`.\packaging\build-windows.ps1` from PowerShell. Pushing a `v*` version tag
builds the installer and publishes it as a GitHub Release asset.

Workbooks continue to use the `.pcel` format and remain compatible with
existing PyCell files.

The starter workbook contains `sales` (a DataFrame) and `matrix` (a NumPy
array). Try commands such as `sales.head()` or
`sales = pd.DataFrame({'Name': ['Ada', 'Grace'], 'Score': [98, 95]})`.
Use `import pandas as pd` or `import numpy as np` in the Python bar as needed;
the aliases `pd` and `np` are available from startup.

## Workbooks

`.pcel` files are versioned JSON documents containing the worksheet names,
types, values, and DataFrame labels. Opening one restores those objects into
the active Python session; Python package installations remain in the project
virtual environment and are not embedded in the workbook.

Supported worksheets are pandas DataFrames, two-dimensional NumPy arrays, and
rectangular lists of lists. Edit a cell and press Enter to commit it. The
Python bar is the place to add, reshape, or otherwise manipulate worksheets.

Run the Python worker integration test with
`python -m unittest discover -s tests`.
