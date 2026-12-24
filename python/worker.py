import ast
import base64
import contextlib
import hashlib
import html
import importlib.metadata
import io
import json
import math
import os
import re
import shutil
import socket
import sys
import tempfile
import threading
import traceback
from pathlib import Path

try:
    import numpy as np
    import pandas as pd
except Exception as error:
    print(json.dumps({"ok": False, "error": f"Python dependencies are missing: {error}"}), flush=True)
    raise SystemExit(1)


def new_namespace():
    return {"pd": pd, "np": np}


namespace = new_namespace()
namespace["Frame1"] = pd.DataFrame([[""]])

CHART_PACKAGES = {
    "matplotlib": "matplotlib",
    "seaborn": "seaborn",
    "plotly": "plotly",
    "bokeh": "bokeh",
    "altair": "altair",
    "pygal": "pygal",
    "plotnine": "plotnine",
    "geoplotlib": "geoplotlib",
    "dash": "dash",
}
COMMON_EXTENSIONS = [
    "requests",
    "scipy",
    "matplotlib",
    "seaborn",
    "plotly",
    "openpyxl",
    "pillow",
    "scikit-learn",
    "beautifulsoup4",
    "sqlalchemy",
]
requirements = {}
command_history = []
chart_pages = {}
dash_servers = {}
dll_directories = []
chart_output_dir = Path(tempfile.mkdtemp(prefix="pitoceli-charts-"))


def canonical_package_name(name):
    return re.sub(r"[-_.]+", "-", name).lower()


def requirements_list(values=None):
    values = requirements if values is None else values
    return [{"name": name, "version": version} for name, version in sorted(values.items())]


def package_cache_root():
    root = os.environ.get("PITOCELI_DATA_DIR")
    if not root:
        root = os.environ.get("LOCALAPPDATA") or os.environ.get("APPDATA")
    if not root:
        root = Path.home() / ".local" / "share"
    path = Path(root) / "Pitoceli" / "chart-packages"
    path.mkdir(parents=True, exist_ok=True)
    return path


def extension_root():
    return package_cache_root().parent / "extensions"


def activate_installed_extensions():
    root = extension_root()
    root.mkdir(parents=True, exist_ok=True)
    for path in sorted(root.iterdir()):
        if path.is_dir():
            activate_package_path(path)


def requirement_cache_path(values):
    cache_key = {
        "python": list(sys.version_info[:2]),
        "platform": sys.platform,
        "requirements": sorted(values.items()),
    }
    digest = hashlib.sha256(
        json.dumps(cache_key, sort_keys=True).encode("utf-8")
    ).hexdigest()
    return package_cache_root() / digest


def activate_package_path(path):
    path = Path(path)
    if str(path) not in sys.path:
        sys.path.insert(0, str(path))
    if hasattr(os, "add_dll_directory"):
        for dll_path in path.glob("*.libs"):
            dll_directories.append(os.add_dll_directory(str(dll_path)))


activate_installed_extensions()


def installed_versions(path):
    versions = {}
    for distribution in importlib.metadata.distributions(path=[str(path)]):
        name = distribution.metadata.get("Name")
        if name:
            versions[canonical_package_name(name)] = distribution.version
    return versions


def extension_options():
    installed = {
        canonical_package_name(distribution.metadata.get("Name", ""))
        for distribution in importlib.metadata.distributions()
    }
    return [
        name
        for name in COMMON_EXTENSIONS
        if canonical_package_name(name) not in installed
    ]


def extension_is_installed(name):
    canonical_name = canonical_package_name(name)
    return any(
        canonical_package_name(distribution.metadata.get("Name", "")) == canonical_name
        for distribution in importlib.metadata.distributions()
    )


def installed_extensions():
    installed = {}
    for distribution in importlib.metadata.distributions():
        name = distribution.metadata.get("Name")
        if name:
            installed[canonical_package_name(name)] = {
                "name": name,
                "version": distribution.version,
            }
    return sorted(installed.values(), key=lambda item: item["name"].lower())


def install_extension(name):
    if not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]*", name):
        raise ValueError("Enter a valid Python package name.")

    root = extension_root()
    root.mkdir(parents=True, exist_ok=True)
    canonical_name = canonical_package_name(name)
    target_path = root / canonical_name
    temporary_path = Path(tempfile.mkdtemp(prefix="extension-", dir=str(root)))
    output = io.StringIO()
    try:
        from pip._internal.cli.main import main as pip_main

        arguments = [
            "install",
            "--disable-pip-version-check",
            "--no-warn-script-location",
            "--ignore-installed",
            "--target",
            str(temporary_path),
            name,
        ]
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            result = pip_main(arguments)
        if result != 0:
            details = output.getvalue().strip()
            raise RuntimeError(
                f"Could not install Python extension {name}. "
                f"Check the package name, internet connection, and Python compatibility.\n"
                f"{details[-4000:]}"
            )
        version = installed_versions(temporary_path).get(canonical_name)
        if not version:
            raise RuntimeError(f"pip did not install package metadata for {name}.")

        if target_path.exists():
            shutil.rmtree(target_path)
        temporary_path.replace(target_path)
        activate_package_path(target_path)
        return f"Installed {name} {version} with pip."
    except Exception:
        if temporary_path.exists():
            shutil.rmtree(temporary_path)
        raise


def install_package_set(requested, new_packages=()):
    packages = dict(requested)
    for name in new_packages:
        packages.setdefault(name, None)
    cache_path = requirement_cache_path(packages)
    marker = cache_path / "pitoceli-requirements.json"
    if marker.is_file():
        try:
            cached = json.loads(marker.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            cached = None
        if cached == requirements_list(packages):
            activate_package_path(cache_path)
            resolved = dict(packages)
            requirements.update(resolved)
            return resolved

    temporary_path = Path(
        tempfile.mkdtemp(prefix="install-", dir=str(package_cache_root()))
    )
    arguments = [
        "install",
        "--disable-pip-version-check",
        "--no-warn-script-location",
        "--ignore-installed",
        "--target",
        str(temporary_path),
    ]
    for name, version in sorted(packages.items()):
        arguments.append(f"{name}=={version}" if version else name)

    output = io.StringIO()
    try:
        from pip._internal.cli.main import main as pip_main

        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            result = pip_main(arguments)
        if result != 0:
            details = output.getvalue().strip()
            raise RuntimeError(
                f"Could not install chart libraries ({', '.join(packages)}). "
                f"Check your internet connection and Python compatibility.\n{details[-4000:]}"
            )

        available = installed_versions(temporary_path)
        resolved = {}
        for name, version in sorted(packages.items()):
            actual_version = available.get(canonical_package_name(name))
            if not actual_version:
                raise RuntimeError(
                    f"Package installer did not produce metadata for {name}."
                )
            if version and actual_version != version:
                raise RuntimeError(
                    f"Expected {name} {version}, but pip installed {actual_version}."
                )
            resolved[name] = actual_version

        final_path = requirement_cache_path(resolved)
        final_marker = final_path / "pitoceli-requirements.json"
        if final_marker.is_file():
            shutil.rmtree(temporary_path)
        else:
            final_path.parent.mkdir(parents=True, exist_ok=True)
            temporary_path.joinpath("pitoceli-requirements.json").write_text(
                json.dumps(requirements_list(resolved), indent=2),
                encoding="utf-8",
            )
            temporary_path.replace(final_path)
        activate_package_path(final_path)
        requirements.update(resolved)
        return resolved
    except Exception:
        if temporary_path.exists():
            shutil.rmtree(temporary_path)
        raise


def chart_imports(code):
    try:
        tree = ast.parse(code)
    except SyntaxError:
        return set()
    found = set()
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            roots = (alias.name.split(".", 1)[0] for alias in node.names)
        elif isinstance(node, ast.ImportFrom) and node.module:
            roots = (node.module.split(".", 1)[0],)
        else:
            continue
        for root in roots:
            package = CHART_PACKAGES.get(root)
            if package:
                found.add(package)
    return found


def chart_library_for(value):
    module = type(value).__module__
    if module.startswith("matplotlib.") or module.startswith("seaborn."):
        if callable(getattr(value, "savefig", None)) or getattr(value, "figure", None):
            return "matplotlib"
    if module.startswith("plotly.") and callable(getattr(value, "to_html", None)):
        return "plotly"
    if module.startswith("bokeh."):
        return "bokeh"
    if module.startswith("altair.") and callable(getattr(value, "to_html", None)):
        return "altair"
    if module.startswith("pygal.") and callable(getattr(value, "render", None)):
        return "pygal"
    if module.startswith("plotnine.") and callable(getattr(value, "draw", None)):
        return "plotnine"
    if module.startswith("dash.") and type(value).__name__ == "Dash":
        return "dash"
    if getattr(value, "__name__", None) == "geoplotlib" or module == "geoplotlib":
        config = getattr(value, "_global_config", None)
        if config and config.layers:
            return "geoplotlib"
    return None


def write_chart_page(name, content):
    filename = hashlib.sha256(name.encode("utf-8")).hexdigest() + ".html"
    path = chart_output_dir / filename
    path.write_text(content, encoding="utf-8")
    return path.as_uri()


def matplotlib_html(value, title):
    figure = value if callable(getattr(value, "savefig", None)) else value.figure
    output = io.BytesIO()
    figure.savefig(output, format="svg", bbox_inches="tight")
    return (
        "<!doctype html><html><head><meta charset=\"utf-8\">"
        f"<title>{html.escape(title)}</title>"
        "<style>body{margin:0;padding:16px;font-family:sans-serif}"
        "svg{max-width:100%;height:auto}</style></head><body>"
        + output.getvalue().decode("utf-8")
        + "</body></html>"
    )


def dash_view(value, name):
    existing = dash_servers.get(name)
    if existing and existing["app"] is value:
        return existing["url"]

    from werkzeug.serving import make_server

    probe = socket.socket()
    probe.bind(("127.0.0.1", 0))
    port = probe.getsockname()[1]
    probe.close()
    server = make_server("127.0.0.1", port, value.server)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    url = f"http://127.0.0.1:{port}/"
    dash_servers[name] = {"app": value, "server": server, "thread": thread, "url": url}
    return url


def geoplotlib_html(module, title):
    filename = hashlib.sha256(title.encode("utf-8")).hexdigest() + ".png"
    image_path = chart_output_dir / filename
    config = module._global_config
    layers = list(config.layers)
    try:
        module.savefig(str(image_path))
    finally:
        config.layers = layers
        config.savefig = None
    encoded = base64.b64encode(image_path.read_bytes()).decode("ascii")
    return (
        "<!doctype html><html><head><meta charset=\"utf-8\">"
        f"<title>{html.escape(title)}</title></head><body>"
        f"<img alt=\"{html.escape(title)}\" style=\"max-width:100%\" "
        f"src=\"data:image/png;base64,{encoded}\"></body></html>"
    )


def render_chart(name, value, library):
    module = type(value).__module__
    if library == "dash":
        return dash_view(value, name)
    if library == "geoplotlib":
        content = geoplotlib_html(value, name)
    elif library == "matplotlib":
        content = matplotlib_html(value, name)
    elif library == "plotnine":
        content = matplotlib_html(value.draw(), name)
    elif library == "plotly":
        content = value.to_html(full_html=True, include_plotlyjs="cdn")
    elif library == "bokeh":
        from bokeh.embed import file_html
        from bokeh.resources import INLINE

        content = file_html(value, INLINE, title=name)
    elif library == "altair":
        content = value.to_html()
    elif library == "pygal":
        svg = value.render(is_unicode=True)
        if isinstance(svg, bytes):
            svg = svg.decode("utf-8")
        content = (
            "<!doctype html><html><head><meta charset=\"utf-8\">"
            f"<title>{html.escape(name)}</title></head><body>{svg}</body></html>"
        )
    else:
        raise ValueError(f"Unsupported chart type from {module}")
    return write_chart_page(name, content)


def refresh_chart_pages():
    global chart_pages
    pages = {}
    seen = set()
    for name, value in namespace.items():
        if not name.isidentifier() or name.startswith("_"):
            continue
        library = chart_library_for(value)
        if not library:
            continue
        identity = id(value.figure) if library == "matplotlib" and getattr(value, "figure", None) else id(value)
        if identity in seen:
            continue
        seen.add(identity)
        pages[name] = {
            "library": library,
            "url": render_chart(name, value, library),
        }
    chart_pages = pages


def worksheet_snapshot():
    sheets = get_sheets()
    existing_names = {sheet["name"] for sheet in sheets}
    for sheet in sheets:
        chart = chart_pages.get(sheet["name"])
        if chart:
            sheet["kind"] = "chart"
            sheet["library"] = chart["library"]
            sheet["view_url"] = chart["url"]
            sheet["columns"] = []
            sheet["index"] = []
            sheet["data"] = []
    for name, chart in chart_pages.items():
        if name in existing_names:
            continue
        sheets.append(
            {
                "name": name,
                "kind": "chart",
                "columns": [],
                "index": [],
                "data": [],
                "library": chart["library"],
                "view_url": chart["url"],
            }
        )
    return sheets


def state_fields():
    return {
        "sheets": worksheet_snapshot(),
        "python_code": list(command_history),
        "requirements": requirements_list(),
    }


def excel_sheet_title(name, used):
    base = re.sub(r"[\[\]:*?/\\]", "_", name).strip("'")[:31] or "Sheet"
    title = base
    suffix_number = 2
    while title.lower() in used:
        suffix = f" ({suffix_number})"
        title = f"{base[: 31 - len(suffix)]}{suffix}"
        suffix_number += 1
    used.add(title.lower())
    return title


def export_xlsx(path):
    if not isinstance(path, str) or not path:
        raise ValueError("An export path is required.")

    used_titles = set()
    exported = 0
    with pd.ExcelWriter(path, engine="openpyxl") as writer:
        for sheet in get_sheets():
            if sheet["kind"] == "chart":
                continue
            title = excel_sheet_title(sheet["name"], used_titles)
            value = namespace[sheet["name"]]
            if isinstance(value, pd.DataFrame):
                value.to_excel(writer, sheet_name=title)
            else:
                pd.DataFrame(sheet["data"]).to_excel(
                    writer, sheet_name=title, index=False
                )
            exported += 1
        if exported == 0:
            pd.DataFrame().to_excel(writer, sheet_name="Sheet1", index=False)
    return f"Exported {exported} worksheet(s) to {path}."


def capture_chart_requirements():
    for root, package in CHART_PACKAGES.items():
        if root in sys.modules or any(
            name.startswith(root + ".") for name in sys.modules
        ):
            try:
                version = importlib.metadata.version(package)
            except importlib.metadata.PackageNotFoundError:
                continue
            requirements.setdefault(package, version)


def execute_code(code, record=True):
    imports = chart_imports(code) - requirements.keys()
    if imports:
        install_package_set(requirements, imports)

    output = io.StringIO()
    result_text = ""
    with contextlib.redirect_stdout(output):
        try:
            compiled = compile(code, "<pitoceli>", "eval")
        except SyntaxError:
            compiled = compile(code, "<pitoceli>", "exec")
            exec(compiled, namespace)
        else:
            result = eval(compiled, namespace)
            if result is not None:
                result_text = repr(result)

    printed = output.getvalue().rstrip()
    if printed and result_text:
        result_text = f"{printed}\n{result_text}"
    elif printed:
        result_text = printed

    if "geoplotlib" in sys.modules:
        namespace.setdefault("geoplotlib", sys.modules["geoplotlib"])
    capture_chart_requirements()
    if record:
        command_history.append(code)
    return result_text

def json_value(value):
    if value is None or value is pd.NA or value is pd.NaT:
        return None
    if isinstance(value, (str, bool, int)):
        return value
    if isinstance(value, float):
        return value if math.isfinite(value) else None
    if isinstance(value, (np.integer,)):
        return int(value)
    if isinstance(value, (np.floating,)):
        number = float(value)
        return number if math.isfinite(number) else None
    if isinstance(value, np.bool_):
        return bool(value)
    if isinstance(value, np.datetime64):
        return str(value)
    if hasattr(value, "isoformat"):
        return value.isoformat()
    if isinstance(value, (list, tuple, np.ndarray)):
        return [json_value(item) for item in value]
    return str(value)


def is_2d_list(value):
    return (
        isinstance(value, list)
        and len(value) > 0
        and all(isinstance(row, (list, tuple)) for row in value)
        and len({len(row) for row in value}) == 1
    )


def get_sheets():
    sheets = []
    for name, value in namespace.items():
        if not name.isidentifier() or name.startswith("_"):
            continue
        if isinstance(value, pd.DataFrame):
            sheets.append(
                {
                    "name": name,
                    "kind": "dataframe",
                    "columns": [json_value(column) for column in value.columns.tolist()],
                    "index": [json_value(index) for index in value.index.tolist()],
                    "data": [
                        [json_value(cell) for cell in row]
                        for row in value.itertuples(index=False, name=None)
                    ],
                }
            )
        elif isinstance(value, np.ndarray) and value.ndim == 2:
            sheets.append(
                {
                    "name": name,
                    "kind": "array",
                    "columns": [],
                    "index": [],
                    "data": [[json_value(cell) for cell in row] for row in value.tolist()],
                }
            )
        elif is_2d_list(value):
            sheets.append(
                {
                    "name": name,
                    "kind": "list",
                    "columns": [],
                    "index": [],
                    "data": [[json_value(cell) for cell in row] for row in value],
                }
            )
    return sheets


def parse_cell(text):
    if text == "":
        return None
    try:
        return ast.literal_eval(text)
    except (ValueError, SyntaxError):
        return text


def handle(message):
    global namespace
    action = message.get("action")
    if action == "snapshot":
        refresh_chart_pages()
        return {"ok": True, **state_fields()}

    if action == "new":
        namespace = new_namespace()
        namespace["Frame1"] = pd.DataFrame([[""]])
        requirements.clear()
        command_history.clear()
        stop_dash_servers()
        dash_servers.clear()
        refresh_chart_pages()
        return {"ok": True, **state_fields()}

    if action == "run_script":
        code = message.get("code")
        if not isinstance(code, str):
            raise ValueError("Python script content must be text.")

        previous_namespace = namespace
        previous_requirements = dict(requirements)
        previous_history = list(command_history)
        namespace = new_namespace()
        requirements.clear()
        command_history.clear()
        try:
            result = execute_code(code)
            refresh_chart_pages()
        except Exception:
            namespace = previous_namespace
            requirements.clear()
            requirements.update(previous_requirements)
            command_history.clear()
            command_history.extend(previous_history)
            refresh_chart_pages()
            return {
                "ok": False,
                **state_fields(),
                "error": traceback.format_exc().rstrip(),
            }
        return {"ok": True, **state_fields(), "result": result}

    if action == "export_xlsx":
        result = export_xlsx(message.get("path"))
        return {"ok": True, "result": result}

    if action == "extension_options":
        return {"ok": True, "extensions": extension_options()}

    if action == "installed_extensions":
        return {"ok": True, "installed_extensions": installed_extensions()}

    if action == "ensure_extension":
        name = message.get("name")
        if not isinstance(name, str) or not re.fullmatch(
            r"[A-Za-z0-9][A-Za-z0-9._-]*", name
        ):
            raise ValueError("Enter a valid Python package name.")
        result = (
            f"{name} is already installed."
            if extension_is_installed(name)
            else install_extension(name)
        )
        return {"ok": True, "result": result, "extensions": extension_options()}

    if action == "install_extension":
        result = install_extension(message.get("name"))
        return {"ok": True, "result": result, "extensions": extension_options()}

    if action == "eval":
        code = message.get("code", "")
        try:
            result_text = execute_code(code)
            refresh_chart_pages()
            return {"ok": True, **state_fields(), "result": result_text}
        except Exception:
            return {
                "ok": False,
                **state_fields(),
                "error": traceback.format_exc().rstrip(),
            }

    if action == "set_cell":
        name = message.get("name", "")
        row = int(message["row"])
        column = int(message["column"])
        value = parse_cell(message.get("value", ""))
        target = namespace.get(name)
        if isinstance(target, pd.DataFrame):
            target.iat[row, column] = value
        elif isinstance(target, np.ndarray) and target.ndim == 2:
            target[row, column] = value
        elif is_2d_list(target):
            target[row][column] = value
        else:
            raise ValueError(f"{name!r} is no longer a worksheet")
        refresh_chart_pages()
        return {"ok": True, **state_fields()}

    if action == "load":
        document = message.get("document", {})
        if document.get("format") != "pcel" or document.get("version") != 1:
            raise ValueError("Unsupported or invalid .pcel workbook")

        loaded_requirements = {}
        supported_packages = set(CHART_PACKAGES.values())
        for item in document.get("requirements", []):
            name = item.get("name")
            version = item.get("version")
            if (
                name not in supported_packages
                or not isinstance(version, str)
                or not re.fullmatch(r"[A-Za-z0-9.+!_-]+", version)
            ):
                raise ValueError(f"Invalid chart library requirement: {item!r}")
            loaded_requirements[name] = version

        code = document.get("python_code", [])
        if not isinstance(code, list) or not all(isinstance(item, str) for item in code):
            raise ValueError("Invalid Python command history in .pcel workbook")

        if loaded_requirements:
            install_package_set(loaded_requirements)

        previous_namespace = namespace
        previous_requirements = dict(requirements)
        previous_history = list(command_history)
        namespace = new_namespace()
        requirements.clear()
        requirements.update(loaded_requirements)
        command_history.clear()
        command_history.extend(code)
        try:
            for command in code:
                execute_code(command, record=False)

            loaded = {}
            for name, value in namespace.items():
                if name.isidentifier() and not name.startswith("_"):
                    loaded[name] = value

            for sheet in document.get("sheets", []):
                name = sheet.get("name", "")
                if not name.isidentifier() or name.startswith("_"):
                    raise ValueError(f"Invalid worksheet name: {name!r}")
                data = sheet.get("data", [])
                kind = sheet.get("kind")
                if kind == "dataframe":
                    loaded[name] = pd.DataFrame(
                        data=data,
                        index=sheet.get("index") or None,
                        columns=sheet.get("columns") or None,
                    )
                elif kind == "array":
                    loaded[name] = np.array(data)
                elif kind == "list":
                    loaded[name] = data
                elif kind != "chart":
                    raise ValueError(f"Unsupported worksheet type: {kind!r}")
            namespace.clear()
            namespace.update(loaded)
            refresh_chart_pages()
        except Exception:
            namespace = previous_namespace
            requirements.clear()
            requirements.update(previous_requirements)
            command_history.clear()
            command_history.extend(previous_history)
            raise

        return {"ok": True, **state_fields()}

    raise ValueError(f"Unknown action: {action!r}")


def stop_dash_servers():
    for entry in dash_servers.values():
        entry["server"].shutdown()


try:
    for line in sys.stdin:
        try:
            message = json.loads(line)
            response = handle(message)
        except Exception:
            response = {"ok": False, "error": traceback.format_exc().rstrip()}
        print(json.dumps(response, allow_nan=False), flush=True)
finally:
    stop_dash_servers()
