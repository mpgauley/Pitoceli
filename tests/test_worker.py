import json
import os
import subprocess
import sys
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

    def test_edit_and_restore_workbook(self):
        created = self.request(
            {"action": "eval", "code": "frame = pd.DataFrame({'value': [4, 5]}, index=['r1', 'r2'])"}
        )
        self.assertEqual(created["sheets"][-1]["name"], "frame")

        edited = self.request(
            {"action": "set_cell", "name": "frame", "row": 1, "column": 0, "value": "11"}
        )
        frame = edited["sheets"][-1]
        self.assertEqual(frame["data"][1][0], 11)
        self.assertEqual(frame["index"], ["r1", "r2"])

        document = {
            "format": "pcel",
            "version": 1,
            "python_environment": ".venv",
            "sheets": edited["sheets"],
        }
        restored = self.request({"action": "load", "document": document})
        frame = next(sheet for sheet in restored["sheets"] if sheet["name"] == "frame")
        self.assertEqual(frame["data"][1][0], 11)
        self.assertEqual(frame["columns"], ["value"])
        self.assertEqual(frame["index"], ["r1", "r2"])


if __name__ == "__main__":
    unittest.main()
