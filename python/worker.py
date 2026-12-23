import ast
import contextlib
import io
import json
import math
import sys
import traceback

try:
    import numpy as np
    import pandas as pd
except Exception as error:
    print(json.dumps({"ok": False, "error": f"Python dependencies are missing: {error}"}), flush=True)
    raise SystemExit(1)


def new_namespace():
    return {"pd": pd, "np": np}


namespace = new_namespace()
namespace["sales"] = pd.DataFrame(
    {
        "Product": ["Apples", "Oranges", "Pears", "Bananas"],
        "Units": [12, 8, 15, 20],
        "Price": [1.25, 1.50, 2.00, 0.75],
    }
)
namespace["matrix"] = np.array([[1, 2, 3], [4, 5, 6], [7, 8, 9]])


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
    action = message.get("action")
    if action == "snapshot":
        return {"ok": True, "sheets": get_sheets()}

    if action == "eval":
        code = message.get("code", "")
        output = io.StringIO()
        result_text = ""
        try:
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
            return {"ok": True, "sheets": get_sheets(), "result": result_text}
        except Exception:
            return {
                "ok": False,
                "sheets": get_sheets(),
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
        return {"ok": True, "sheets": get_sheets()}

    if action == "load":
        document = message.get("document", {})
        if document.get("format") != "pcel" or document.get("version") != 1:
            raise ValueError("Unsupported or invalid .pcel workbook")

        loaded = new_namespace()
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
            else:
                raise ValueError(f"Unsupported worksheet type: {kind!r}")
        namespace.clear()
        namespace.update(loaded)
        return {"ok": True, "sheets": get_sheets()}

    raise ValueError(f"Unknown action: {action!r}")


for line in sys.stdin:
    try:
        message = json.loads(line)
        response = handle(message)
    except Exception:
        response = {"ok": False, "error": traceback.format_exc().rstrip()}
    print(json.dumps(response, allow_nan=False), flush=True)
