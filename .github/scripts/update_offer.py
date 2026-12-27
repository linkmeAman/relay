#!/usr/bin/env python3
"""The announcement file updates/android.json: which version the app offers (ADR-074 Decision 1).

  update_offer.py check                format only, no network
  update_offer.py check --base REF     also compare with what REF offers and offered before; if the
                                       offer differs from REF, also compare it with the release.
                                       On main, REF is HEAD: only the history counts then
  update_offer.py check --release      also compare it with the published release in any case
  update_offer.py write VERSION [--news LINE [--news LINE]]   offer a published release
  update_offer.py withdraw             offer nothing

Run from the repository root. Comparing and writing download the release and need ANDROID_HOME and
ANDROID_SIGNING_CERT_SHA256; GH_TOKEN is optional.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unicodedata
import urllib.error
import urllib.request

from release_apks import Refused, check_apk, file_names, is_version, read_badging

FILE = 'updates/android.json'
DOWNLOADS = 'https://github.com/linkmeAman/relay/releases/download'
RELEASES = 'https://api.github.com/repos/linkmeAman/relay/releases/tags'
NOTHING = '{"format": 1, "offer": null}\n'
LARGEST_FILE = 16 * 1024
LARGEST_APK = 300 * 1024 * 1024
DIRECTION_OVERRIDES = {chr(code) for code in (*range(0x202A, 0x202F), *range(0x2066, 0x206A))}


def require(condition, text):
    if not condition:
        raise Refused(f'{FILE}: {text}')


def fields(value, names, where):
    require(isinstance(value, dict), f'{where} must be an object.')
    require(set(value) == set(names), f'{where} must have exactly the fields {", ".join(names)}.')


def whole_number(value, lowest, highest, where):
    require(type(value) is int and lowest <= value <= highest, f'{where} must be a whole number from {lowest} to {highest}.')


def no_duplicates(pairs):
    require(len(dict(pairs)) == len(pairs), 'a field is there twice.')
    return dict(pairs)


def check_news(news):
    require(isinstance(news, list) and len(news) <= 2, 'news must be a list of at most 2 lines.')
    for line in news:
        require(isinstance(line, str) and line.strip() and len(line) <= 120, 'each line of news must have 1 to 120 characters.')
        require(not any(unicodedata.category(char) in ('Cc', 'Cs', 'Zl', 'Zp') or char in DIRECTION_OVERRIDES for char in line),
                'news must not have control characters, line breaks or direction overrides.')


def check_format(data):
    """Return the offer, or None when nothing is offered."""
    require(len(data) <= LARGEST_FILE, f'larger than {LARGEST_FILE} bytes.')
    try:
        content = json.loads(data.decode(), object_pairs_hook=no_duplicates)
    except (ValueError, RecursionError):
        raise Refused(f'{FILE}: not valid JSON in UTF-8.') from None
    fields(content, ('format', 'offer'), 'the file')
    whole_number(content['format'], 1, 1, 'format')
    offer = content['offer']
    if offer is None:
        return None
    fields(offer, ('version', 'build', 'min_sdk', 'news', 'files'), 'offer')
    require(isinstance(offer['version'], str) and is_version(offer['version']),
            'version must be MAJOR.MINOR.PATCH with an optional suffix, at most 32 characters.')
    whole_number(offer['build'], 1, 999, 'build')
    whole_number(offer['min_sdk'], 24, 99, 'min_sdk')
    check_news(offer['news'])
    names = file_names(offer['version'])
    fields(offer['files'], tuple(names), 'files')
    for kind, name in names.items():
        file = offer['files'][kind]
        fields(file, ('name', 'size', 'sha256'), kind)
        require(file['name'] == name, f'the name of {kind} must be {name}.')
        whole_number(file['size'], 1, LARGEST_APK, f'the size of {kind}')
        require(isinstance(file['sha256'], str) and re.fullmatch('[0-9a-f]{64}', file['sha256']),
                f'the sha256 of {kind} must be 64 lower-case hex characters.')
    return offer


def git(*args):
    return subprocess.run(['git', *args], capture_output=True, text=True)


def check_history(offer, base):
    """Never below a build that was offered before, and never other files under the same build.
    Return whether the offer differs from the one in `base`."""
    log = git('log', '--format=%H', base, '--', FILE)
    if log.returncode:
        raise Refused(f'The history of {base} can not be read.')
    before = []
    for commit in log.stdout.split():
        try:
            before.append(json.loads(git('show', f'{commit}:{FILE}').stdout)['offer'])
        except (ValueError, KeyError, TypeError):
            continue  # The app never read an offer from such a file either.
    if offer is None:
        return False
    for old in filter(None, before):
        require(offer['build'] >= old['build'], f'build {offer["build"]} is lower than {old["build"]}, which was offered before.')
        same = all(offer[key] == old[key] for key in ('version', 'files'))
        require(offer['build'] != old['build'] or same, f'build {old["build"]} was offered before with another version or other files.')
    return not before or offer != before[0]


def fetch(address, target, limit, token=None):
    """Download at most `limit` bytes; return size and SHA-256."""
    request = urllib.request.Request(address)
    if token:
        request.add_unredirected_header('Authorization', f'Bearer {token}')
    digest, size = hashlib.sha256(), 0
    with urllib.request.urlopen(request, timeout=60) as response, open(target, 'wb') as file:
        while part := response.read(1 << 20):
            size += len(part)
            if size > limit:
                raise Refused(f'{address} is larger than {limit} bytes.')
            digest.update(part)
            file.write(part)
    return size, digest.hexdigest()


def download_release(version, folder):
    """Download the four APKs the way the app does; return the `files` part of an offer."""
    listing = folder / 'release.json'
    try:
        fetch(f'{RELEASES}/v{version}', listing, 1 << 20, os.environ.get('GH_TOKEN'))
    except urllib.error.HTTPError as error:
        error.close()
        if error.code == 404:
            raise Refused(f'Release v{version} is not published.') from None
        raise
    release = json.loads(listing.read_text())
    if release['draft']:
        raise Refused(f'Release v{version} is not published.')
    assets = {asset['name'] for asset in release['assets'] if asset['state'] == 'uploaded'}
    files = {}
    for kind, name in file_names(version).items():
        if name not in assets:
            raise Refused(f'Release v{version} has no file {name}.')
        size, digest = fetch(f'{DOWNLOADS}/v{version}/{name}', folder / name, LARGEST_APK)
        files[kind] = {'name': name, 'size': size, 'sha256': digest}
    return files


def check_release(offer):
    with tempfile.TemporaryDirectory() as folder:
        published = download_release(offer['version'], Path(folder))
        for kind, file in published.items():
            for key, what in (('size', 'size'), ('sha256', 'SHA-256')):
                require(offer['files'][kind][key] == file[key], f'the {what} of {file["name"]} is not that of the published file.')
            lowest = check_apk(Path(folder) / file['name'], kind, offer['version'], offer['build'])
            require(offer['min_sdk'] == lowest, f'min_sdk is {offer["min_sdk"]}, but {file["name"]} has {lowest}.')
            print(f'{file["name"]}: same as the published file, signer correct.')


def write_offer(version, news, base):
    if not is_version(version):
        raise Refused('The version must be written like 1.2.3, without "v".')
    check_news(news)
    with tempfile.TemporaryDirectory() as folder:
        files = download_release(version, Path(folder))
        _, _, build, lowest, _ = read_badging(Path(folder) / files['universal']['name'])
        for kind, file in files.items():
            if check_apk(Path(folder) / file['name'], kind, version, build) != lowest:
                raise Refused(f'{file["name"]}: other lowest Android version than the universal APK.')
    offer = {'version': version, 'build': build, 'min_sdk': lowest, 'news': news, 'files': files}
    text = json.dumps({'format': 1, 'offer': offer}, indent=2, ensure_ascii=False) + '\n'
    check_history(check_format(text.encode()), base)
    Path(FILE).write_text(text, encoding='utf-8')
    print(f'{FILE} now offers {version} (build number {build}).')


def main(args):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest='command', required=True)
    check = commands.add_parser('check')
    check.add_argument('--base')
    check.add_argument('--release', action='store_true')
    write = commands.add_parser('write')
    write.add_argument('version')
    write.add_argument('--news', action='append', default=[])
    write.add_argument('--base', default='origin/main')
    commands.add_parser('withdraw')
    options = parser.parse_args(args)

    if options.command == 'withdraw':
        Path(FILE).write_text(NOTHING)
        print(f'{FILE} now offers nothing.')
    elif options.command == 'write':
        write_offer(options.version, options.news, options.base)
    else:
        offer = check_format(Path(FILE).read_bytes())
        changed = options.base is not None and check_history(offer, options.base)
        print(f'{FILE}: valid, offers {offer["version"] if offer else "nothing"}.')
        if offer and (options.release or changed):
            check_release(offer)


if __name__ == '__main__':
    try:
        main(sys.argv[1:])
    except (Refused, OSError) as error:
        sys.exit(f'::error::{error}')
