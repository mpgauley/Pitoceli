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

## Install on Linux

Download the latest `Pitoceli-Linux-x86_64-*.deb` from
[GitHub Releases](https://github.com/mpgauley/Pitoceli/releases/latest) and
install it with:

```bash
sudo apt install ./Pitoceli-Linux-x86_64-*.deb
```

The `.deb` installs the application and bundled Python worker. The
`Pitoceli-Linux-x86_64-*.tar.gz` archive is also available for manual
installation; extract it and run `Pitoceli/run-pitoceli.sh`. Linux release
packages target x86_64 systems with GTK 3, X11 or Wayland, and OpenGL runtime
libraries.

## Run from source on Windows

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

## Run from source on Linux

Install Rust, Python 3, and the Linux development libraries:

```bash
sudo apt install build-essential pkg-config python3-venv libgtk-3-dev \
  libssl-dev libwayland-dev libx11-dev libx11-xcb-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libxcb-randr0-dev libxcb-render0-dev \
  libxcb-shape0-dev libxcb-xfixes0-dev libxcb-xinerama0-dev libxcb-xkb-dev \
  libgl1-mesa-dev
bash setup-linux.sh
```

Build the Linux release packages locally with `bash packaging/build-linux.sh`.
Pushing a `v*` version tag builds and publishes both Windows and Linux
installers.

New workbooks start with a blank 1 × 1 DataFrame named `Frame1`. Use **File >
Import** to load CSV or XLSX data as a DataFrame, or enter Python commands in
the Python bar. CSV and XLSX imports run as `pandas.read_csv` and
`pandas.read_excel` commands, named after the selected file. The aliases `pd`
and `np` are available from startup.

## Workbooks

**File > Save Python script** saves a runnable `.py` file with the Python
imports and formula-bar commands used to build the workbook. Opening a script
in Pitoceli asks for confirmation before running it. Existing `.pcel` files
can still be opened.

Use **File > Export data to XLSX** to export worksheets to an `.xlsx` workbook
that can be opened in Excel, LibreOffice, or Google Sheets.

Supported worksheets are pandas DataFrames, two-dimensional NumPy arrays, and
rectangular lists of lists. Edit a cell and press Enter to commit it. The
Python bar is the place to add, reshape, or otherwise manipulate worksheets.
Expand **Show history** to browse previous commands; select one to restore it to
the input.
Choose **File > Show/Edit Python script** to review or change the full script,
then execute it or close the viewer. Clicking a worksheet cell copies its value
as a Python literal into the formula bar.
Use **Python Libraries > Install Library** to install a suggested or custom
package with pip into Pitoceli's per-user package directory, or **List Installed
Libraries** to view installed packages and versions.

## Chart worksheets

Charts created with Matplotlib, Seaborn, Plotly, Bokeh, Altair, Pygal,
Plotnine, geoplotlib, or Dash appear as separate worksheets. Select a chart
sheet and choose **Open chart in browser**. For example, run:

```python
import matplotlib.pyplot as plt
plt.plot([1, 2, 3], [2, 5, 3])
```

Plotly, Bokeh, Altair, and Dash charts use browser-rendered interactive views
where supported by the library. Matplotlib, Seaborn, Pygal, Plotnine, and
geoplotlib currently render static views; geoplotlib uses its screenshot
exporter and may not install on newer Python versions.

The first import of a chart library installs it into Pitoceli's per-user chart
package cache. Internet access is required for the initial installation.
Workbooks record the detected chart libraries and their exact versions, not
the package files themselves. When opening a workbook containing saved Python
commands or chart requirements, Pitoceli asks for confirmation before
executing or installing anything. Only open workbooks you trust. Dash apps
run locally while Pitoceli is open.

Run the Python worker integration test with
`python -m unittest discover -s tests`.
