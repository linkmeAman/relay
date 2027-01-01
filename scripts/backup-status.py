#!/usr/bin/env python3
"""Report the newest integrity-checked ADR-082 copy and the last failure."""

import argparse
import datetime as dt
import importlib.util
import json
from pathlib import Path
import sys

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("backup_server", Path(__file__).with_name("backup-server.py"))
backup = importlib.util.module_from_spec(spec)
spec.loader.exec_module(backup)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("config", nargs="?", default="~/.config/relay/backup.json")
    args = parser.parse_args()
    latest = None
    destination = None
    try:
        path = Path(args.config).expanduser()
        backup.private(path.parent, True)
        backup.private(path)
        value = json.loads(path.read_text())["destination"]
        folder = backup.local_path(value, "destination")
        backup.private(folder, True)
        destination = folder
        latest = backup.newest_copy(destination)
    except (OSError, ValueError, KeyError, TypeError, backup.Failure):
        pass

    now = dt.datetime.now(dt.timezone.utc)
    good = backup.current_scheduled_day(latest, now)
    if latest:
        hours = int((now - latest).total_seconds() // 3600)
        message = f"The newest good backup is {hours} {'hour' if hours == 1 else 'hours'} old (started {latest:%Y-%m-%d %H:%M:%S UTC})."
    else:
        message = "No good backup found."
    message += " Good." if good else " Today's copy is missing."
    if destination:
        for name in ("last-failure.json", "failure-history.json"):
            try:
                path = destination / name
                backup.private(path)
                failure = json.loads(path.read_text())
                failed_at = dt.datetime.strptime(failure["started"], backup.FORMAT).replace(tzinfo=dt.timezone.utc)
                reason = failure["reason"]
                if not isinstance(reason, str) or not reason.strip():
                    continue
                message += f" The last failure was on {failed_at:%Y-%m-%d at %H:%M:%S UTC}: {' '.join(reason.split()).rstrip('.')}."
                break
            except (OSError, ValueError, KeyError, TypeError, backup.Failure):
                pass
    print(message)
    return 0 if good else 1


if __name__ == "__main__":
    sys.exit(main())
