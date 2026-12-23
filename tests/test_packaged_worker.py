import json
import subprocess
import sys


def main():
    if len(sys.argv) != 2:
        raise SystemExit("Usage: test_packaged_worker.py <worker-executable>")

    process = subprocess.Popen(
        [sys.argv[1]],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    try:
        process.stdin.write(json.dumps({"action": "snapshot"}) + "\n")
        process.stdin.flush()
        response = json.loads(process.stdout.readline())
        if not response.get("ok"):
            raise AssertionError(response.get("error", "Worker snapshot failed"))
        if [sheet["name"] for sheet in response["sheets"]] != ["sales", "matrix"]:
            raise AssertionError("Bundled worker did not return the starter worksheets")

        process.stdin.write(json.dumps({"action": "eval", "code": "sales.shape"}) + "\n")
        process.stdin.flush()
        response = json.loads(process.stdout.readline())
        if not response.get("ok") or response.get("result") != "(4, 3)":
            raise AssertionError("Bundled pandas and NumPy evaluation failed")
    finally:
        process.terminate()
        process.wait(timeout=10)


if __name__ == "__main__":
    main()
