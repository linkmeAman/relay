#!/usr/bin/env python3
"""Checks for the Android release files (ADR-033 Decision 5, ADR-074 Decision 7).

  release_apks.py build-number   the build number in pubspec.yaml may be released
  release_apks.py apks <folder>  the folder holds exactly the four finished APKs of this version

Run from the repository root. `apks` needs ANDROID_HOME and ANDROID_SIGNING_CERT_SHA256.
"""
import os
from pathlib import Path
import re
import subprocess
import sys
import zipfile

PUBSPEC = 'apps/mobile/pubspec.yaml'
PACKAGE = 'dev.relay.app'
TYPES = ('arm64-v8a', 'armeabi-v7a', 'x86_64')
LIBRARIES = {'libapp.so', 'libflutter.so', 'librelay_bridge.so'}
# Android asks before each update of an app with an old target SDK, so it must not go down.
LOWEST_TARGET_SDK = 36
HIGHEST_BUILD = 999
VERSION = r'\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?'


class Refused(Exception):
    """A check failed; the text says which."""


def is_version(text):
    return len(text) <= 32 and re.fullmatch(VERSION, text, re.ASCII) is not None


def parse_pubspec(text):
    match = re.search(r'^version: (\S+)\+([1-9][0-9]*)\s*$', text, re.MULTILINE)
    if not match or not is_version(match[1]):
        raise Refused(f'The version in {PUBSPEC} must be MAJOR.MINOR.PATCH+BUILD, at most 32 characters before the "+".')
    return match[1], int(match[2])


def git(*args):
    return subprocess.run(['git', *args], check=True, capture_output=True, text=True).stdout


def check_build_number():
    """Higher than the number of every other release tag. The tag of this version itself does not
    count: it is there when a tag is built, and in a dry run after the release."""
    version, build = parse_pubspec(Path(PUBSPEC).read_text())
    if build > HIGHEST_BUILD:
        raise Refused(f'The build number of version {version} is {build}; the highest allowed is {HIGHEST_BUILD}.')
    tags = [tag for tag in git('tag', '--list', 'v*').split() if is_version(tag[1:]) and tag != f'v{version}']
    if not tags:
        raise Refused('No earlier release tag found. The checkout needs the whole history with its tags.')
    used, tag = max((parse_pubspec(git('show', f'refs/tags/{tag}:{PUBSPEC}'))[1], tag) for tag in tags)
    if build <= used:
        raise Refused(f'The build number is {build}; it must be higher than {used}, the number of {tag}.')
    print(f'Version {version}, build number {build}; the highest one used before is {used} ({tag}).')


def file_names(version):
    """Kind of APK -> file name, as the announcement file uses them."""
    return {'universal': f'relay-v{version}-android.apk'} | {abi: f'relay-v{version}-android-{abi}.apk' for abi in TYPES}


def build_tool(name):
    """The tool from the newest installed build tools."""
    folders = [path.parent for path in Path(os.environ.get('ANDROID_HOME') or '.').glob(f'build-tools/*/{name}')
               if re.fullmatch(r'[0-9.]+', path.parent.name)]
    if not folders:
        raise Refused(f'{name} not found: set ANDROID_HOME to an Android SDK with build tools.')
    return max(folders, key=lambda folder: [int(part) for part in folder.name.split('.')]) / name


def read_badging(apk):
    """Package name, version name, build number, lowest Android version and target SDK."""
    badging = subprocess.run([build_tool('aapt2'), 'dump', 'badging', apk], capture_output=True, text=True)
    package = re.search(r"^package: name='([^']*)' versionCode='(\d+)' versionName='([^']*)'", badging.stdout, re.MULTILINE)
    lowest = re.search(r"^(?:minSdkVersion|sdkVersion):'(\d+)'", badging.stdout, re.MULTILINE)
    target = re.search(r"^targetSdkVersion:'(\d+)'", badging.stdout, re.MULTILINE)
    if badging.returncode or not (package and lowest and target):
        raise Refused(f'{apk.name}: aapt2 can not read it.')
    return package[1], package[3], int(package[2]), int(lowest[1]), int(target[1])


def check_apk(apk, kind, version, build):
    """Refuse an APK that is not the given version of Relay; return its lowest Android version."""
    def expect(what, found, expected):
        if found != expected:
            raise Refused(f'{apk.name}: {what} is {found}, expected {expected}.')

    package, version_name, build_number, lowest, target = read_badging(apk)
    expect('package name', package, PACKAGE)
    expect('version name', version_name, version)
    expect('build number', build_number, build)
    if target < LOWEST_TARGET_SDK:
        raise Refused(f'{apk.name}: target SDK is {target}, expected {LOWEST_TARGET_SDK} or higher.')

    libraries = {}
    for name in zipfile.ZipFile(apk).namelist():
        if name.startswith('lib/'):
            _, abi, library = name.split('/', 2)
            libraries.setdefault(abi, set()).add(library)
    expect('the list of processor types', sorted(libraries), sorted(TYPES if kind == 'universal' else (kind,)))
    for abi, found in libraries.items():
        if missing := LIBRARIES - found:
            raise Refused(f'{apk.name}: {", ".join(sorted(missing))} missing for {abi}.')

    certificates = subprocess.run([build_tool('apksigner'), 'verify', '--print-certs', apk], capture_output=True, text=True)
    signer = subprocess.run(['bash', Path(__file__).with_name('verify_apk_signer.sh'), os.environ.get('ANDROID_SIGNING_CERT_SHA256', '')],
                            input=certificates.stdout, capture_output=True, text=True)
    if certificates.returncode or signer.returncode:
        raise Refused(f'{apk.name}: wrong signer or signature. {signer.stderr.strip()}')
    return lowest


def check_apks(folder):
    version, build = parse_pubspec(Path(PUBSPEC).read_text())
    names = file_names(version)
    found = sorted(path.name for path in Path(folder).glob('*.apk'))
    if found != sorted(names.values()):
        raise Refused(f'{folder} must hold exactly {sorted(names.values())}, found {found}.')
    for kind, name in names.items():
        lowest = check_apk(Path(folder) / name, kind, version, build)
        print(f'{name}: {PACKAGE} {version}, build number {build}, Android API {lowest} or newer, {kind}, signer correct.')


if __name__ == '__main__':
    try:
        if sys.argv[1:] == ['build-number']:
            check_build_number()
        elif len(sys.argv) == 3 and sys.argv[1] == 'apks':
            check_apks(sys.argv[2])
        else:
            sys.exit(__doc__)
    except Refused as error:
        sys.exit(f'::error::{error}')
