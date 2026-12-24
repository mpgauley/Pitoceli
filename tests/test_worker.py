import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import unittest


class WorkerWorkbookTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.worker = subprocess.Popen(
            [sys.executable, "-u", os.path.join("python", "worker.py")],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
        )

    @classmethod
    def tearDownClass(cls):
        cls.worker.terminate()
        cls.worker.wait(timeout=5)

    def request(self, message):
        self.worker.stdin.write(json.dumps(message) + "\n")
        self.worker.stdin.flush()
        response = json.loads(self.worker.stdout.readline())
        self.assertTrue(response.get("ok"), response.get("error"))
        return response

    def setUp(self):
        self.request(
            {
                "action": "load",
                "document": {
                    "format": "pcel",
                    "version": 1,
                    "sheets": [],
                    "python_code": [],
                    "requirements": [],
                },
            }
        )

    def test_new_workbook_starts_with_blank_frame1(self):
        self.request({"action": "eval", "code": "old_frame = pd.DataFrame({'value': [1]})"})

        created = self.request({"action": "new"})

        self.assertEqual(created["python_code"], [])
        self.assertEqual(
            created["sheets"],
            [
                {
                    "name": "Frame1",
                    "kind": "dataframe",
                    "columns": [0],
                    "index": [0],
                    "data": [[""]],
                }
            ],
        )

    def test_installed_libraries_are_listed_with_versions(self):
        response = self.request({"action": "installed_extensions"})

        libraries = response["installed_extensions"]
        pandas = next(library for library in libraries if library["name"] == "pandas")
        self.assertTrue(pandas["version"])
        self.assertEqual(
            [library["name"].lower() for library in libraries],
            sorted(library["name"].lower() for library in libraries),
        )

    def test_python_script_rebuilds_worksheet_namespace(self):
        script = "frame = pd.DataFrame({'value': [7, 8]})\n\n"

        response = self.request({"action": "run_script", "code": script})

        names = [sheet["name"] for sheet in response["sheets"]]
        self.assertNotIn("Frame1", names)
        self.assertIn("frame", names)
        self.assertEqual(response["python_code"], [script])

    @unittest.skipUnless(importlib.util.find_spec("openpyxl"), "openpyxl is not installed")
    def test_xlsx_export_contains_worksheet_data(self):
        self.request(
            {"action": "eval", "code": "frame = pd.DataFrame({'value': [7, 8]})"}
        )
        with tempfile.TemporaryDirectory() as directory:
            path = os.path.join(directory, "export.xlsx")

            response = self.request({"action": "export_xlsx", "path": path})

            self.assertTrue(os.path.isfile(path))
            import openpyxl

            sheet = openpyxl.load_workbook(path, data_only=True)["frame"]
            self.assertEqual(sheet["B2"].value, 7)
            self.assertEqual(sheet["B3"].value, 8)
            self.assertIn("Exported 1 worksheet", response["result"])

    def test_edit_and_restore_workbook(self):
        created = self.request(
            {"action": "eval", "code": "frame = pd.DataFrame({'value': [4, 5]}, index=['r1', 'r2'])"}
        )
        self.assertIn("frame", [sheet["name"] for sheet in created["sheets"]])

        edited = self.request(
            {"action": "set_cell", "name": "frame", "row": 1, "column": 0, "value": "11"}
        )
        frame = next(sheet for sheet in edited["sheets"] if sheet["name"] == "frame")
        self.assertEqual(frame["data"][1][0], 11)
        self.assertEqual(frame["index"], ["r1", "r2"])

        document = {
            "format": "pcel",
            "version": 1,
            "python_environment": ".venv",
            "sheets": edited["sheets"],
            "python_code": edited["python_code"],
            "requirements": edited["requirements"],
        }
        restored = self.request({"action": "load", "document": document})
        frame = next(sheet for sheet in restored["sheets"] if sheet["name"] == "frame")
        self.assertEqual(frame["data"][1][0], 11)
        self.assertEqual(frame["columns"], ["value"])
        self.assertEqual(frame["index"], ["r1", "r2"])

    def test_chart_only_sheet_survives_workbook_round_trip(self):
        created = self.request(
            {
                "action": "eval",
                "code": (
                    "class FakeFigure:\n"
                    "    def savefig(self, output, **kwargs):\n"
                    "        output.write(b'<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>')\n"
                    "FakeFigure.__module__ = 'matplotlib.pyplot'\n"
                    "fake_chart = FakeFigure()"
                ),
            }
        )
        chart = next(sheet for sheet in created["sheets"] if sheet["name"] == "fake_chart")
        self.assertEqual(chart["kind"], "chart")
        self.assertEqual(chart["library"], "matplotlib")
        self.assertTrue(chart["view_url"].startswith("file:"))

        document = {
            "format": "pcel",
            "version": 1,
            "python_environment": ".venv",
            "sheets": created["sheets"],
            "python_code": created["python_code"],
            "requirements": created["requirements"],
        }
        restored = self.request({"action": "load", "document": document})
        chart = next(sheet for sheet in restored["sheets"] if sheet["name"] == "fake_chart")
        self.assertEqual(chart["kind"], "chart")
        self.assertEqual(chart["library"], "matplotlib")


if __name__ == "__main__":
    unittest.main()
