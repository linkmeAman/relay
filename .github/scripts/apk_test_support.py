"""Small stand-ins for APKs and the Android build tools, shared by the release script tests."""
from pathlib import Path
import sys
import zipfile

SIGNER = 'a' * 64
TYPES = ('arm64-v8a', 'armeabi-v7a', 'x86_64')
LIBRARIES = ('libapp.so', 'libflutter.so', 'librelay_bridge.so')


def make_sdk(root):
    """An Android SDK whose aapt2 and apksigner print what make_apk wrote into the file."""
    for version in ('9.0.0', '36.0.0'):
        tools = Path(root) / 'build-tools' / version
        tools.mkdir(parents=True)
        for tool in ('aapt2', 'apksigner'):
            # Only the newest build tools work, so that a wrong choice fails the tests.
            code = f'print(zipfile.ZipFile(sys.argv[-1]).read({tool!r}).decode())' if version == '36.0.0' else 'sys.exit(1)'
            (tools / tool).write_text(f'#!{sys.executable}\nimport sys, zipfile\n{code}\n')
            (tools / tool).chmod(0o755)
    return str(root)


def make_apk(path, types, version='1.2.3', build=7, package='dev.relay.app', min_sdk=24, target_sdk=36,
             signer=SIGNER, libraries=LIBRARIES):
    with zipfile.ZipFile(path, 'w') as apk:
        apk.writestr('aapt2', f"package: name='{package}' versionCode='{build}' versionName='{version}' compileSdkVersion='36'\n"
                              f"minSdkVersion:'{min_sdk}'\ntargetSdkVersion:'{target_sdk}'\n")
        apk.writestr('apksigner', f'V2 Signer: certificate SHA-256 digest: {signer}\n')
        for abi in types:
            for library in libraries:
                apk.writestr(f'lib/{abi}/{library}', abi)


def make_release(folder, version='1.2.3', **facts):
    """The four APKs of a release."""
    make_apk(Path(folder) / f'relay-v{version}-android.apk', TYPES, version, **facts)
    for abi in TYPES:
        make_apk(Path(folder) / f'relay-v{version}-android-{abi}.apk', (abi,), version, **facts)
