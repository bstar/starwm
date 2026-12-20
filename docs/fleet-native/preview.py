"""Print native application discovery briefs. Only reads Git and projects.list."""
import argparse
import json
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
FAMILY = HERE.parents[2]
TASKS = {
    "starfold": "starfold",
    "staramp": "staramp",
    "starmessages": "starmessages",
    "starflux": "starflux",
    "handoffs": "starflux",
}


def catalog():
    request = {"version": 1, "id": "native-preview", "method": "projects.list", "params": {}}
    reply = json.loads(subprocess.check_output(
        ["starflux", "--api", json.dumps(request)], timeout=10, text=True))
    if not reply["ok"]:
        raise ValueError(reply["error"])
    return reply["result"]["projects"]


def match(rows, root, session):
    matches = []
    for row in rows:
        if row["host"] is not None or (session and row["session"] != session):
            continue
        path = Path(row.get("directory") or "").expanduser()
        if path.is_absolute() and path.resolve() == root:
            matches.append((row["session"], row["id"]))
    return matches


def preview(task, rows, session):
    root = (FAMILY / TASKS[task]).resolve(strict=True)

    def git(*args):
        return subprocess.check_output(
            ["git", "--no-optional-locks", "-C", str(root), *args],
            text=True, timeout=10).strip()

    if Path(git("rev-parse", "--show-toplevel")).resolve() != root:
        raise ValueError(f"Expected repository root {root}")
    targets = match(rows, root, session)
    status = {0: "no exact local project", 1: "matched"}.get(len(targets), "ambiguous")
    if git("status", "--porcelain"):
        status += ", working tree changed"
    print(f"{task} | {status} | {root} | {git('rev-parse', '--short', 'HEAD')}")
    for group, project in targets:
        print(f"  session {group} / project {project}")
    return len(targets) == 1


def prompt(task):
    brief = (HERE / f"{task}.md").read_text()
    assignment = brief.split("\n## ", 1)[0].split("\n\n**First implementation", 1)[0]
    return f"""Discovery only for {TASKS[task]}. Work in the assigned repository.
Read its working instructions. Preserve active sessions, data and in-progress edits.
{assignment}

Target a native-only application UI. Retire Kitty and text-cell presenters.
Identify terminal dependencies to remove and the native replacement for each.
Keep command-line launchers, headless APIs, SSH and real shell and agent PTYs.
Apply the native rules in STAR/CORE docs/playtronics/README.md.
Return a review packet with the base commit, relevant source paths, current
behavior, measurements or explicit gaps, two design options, a recommended
first change, dependencies, test plan and rollback. Use isolated fixtures.
Do not change code, start live jobs, send messages or delegate further.
Stop after reporting. Implementation is a separate assignment."""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("task", nargs="?", choices=TASKS)
    parser.add_argument("--session", help="restrict matches to this FLUX session ID")
    args = parser.parse_args()
    print("Read-only preview. No delivery.")
    try:
        rows = catalog()
        tasks = [args.task] if args.task else list(TASKS)
        matches = [preview(task, rows, args.session) for task in tasks]
        if args.task:
            print()
            print(prompt(args.task))
        return 0 if all(matches) else 2
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    raise SystemExit(main())
