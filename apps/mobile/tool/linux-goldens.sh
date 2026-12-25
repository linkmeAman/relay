#!/usr/bin/env bash
# Regenerates the golden baselines, core/ui and the feature screens, in a Linux
# container (UIA-040, UID-040).
#
# Linux owns the goldens: CI renders them on ubuntu-24.04 with Flutter 3.50.2, and
# macOS anti-aliasing differs, so never update them on the Mac. This script builds a
# cached local image once (Ubuntu 24.04 plus the official Flutter Linux tarball) and
# runs the golden tests in it.
#
#   tool/linux-goldens.sh            # regenerate (flutter test --update-goldens)
#   tool/linux-goldens.sh --verify   # check the committed PNGs without updating
#
# The tarball is x86_64, so the image is built and run as linux/amd64 (emulated on
# Apple silicon; slow). With Podman on macOS, export DOCKER_HOST to the machine
# socket first if `podman` cannot reach it.
set -euo pipefail

readonly FLUTTER_VERSION=3.50.2
# -r2 invalidates cached images built before libglu1-mesa was added to the Containerfile.
readonly IMAGE="relay-flutter:${FLUTTER_VERSION}-r2"
readonly PLATFORM=linux/amd64
readonly TARBALL="https://storage.googleapis.com/flutter_infra_release/releases/stable/linux/flutter_linux_${FLUTTER_VERSION}-stable.tar.xz"
# The container's shell expands the pattern, below apps/mobile.
readonly GOLDENS='test/core/ui/goldens test/features/*/presentation/goldens'

usage() {
  echo "usage: $0 [--verify]" >&2
}

mode=update
case "${1:-}" in
  '') ;;
  --verify) mode=verify ;;
  -h | --help)
    usage
    exit 0
    ;;
  *)
    usage
    exit 2
    ;;
esac

if ! command -v podman >/dev/null 2>&1; then
  echo "linux-goldens: podman is not installed" >&2
  exit 1
fi

cd "$(dirname "$0")/.."

if ! podman image exists "$IMAGE"; then
  echo "linux-goldens: building $IMAGE ($PLATFORM) once; this downloads Flutter"
  context="$(mktemp -d)"
  trap 'rm -rf "$context"' EXIT
  cat >"$context/Containerfile" <<CONTAINERFILE
FROM docker.io/library/ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \\
 && apt-get install -y --no-install-recommends git curl xz-utils unzip ca-certificates libglu1-mesa \\
 && rm -rf /var/lib/apt/lists/*
RUN curl -fsSL "$TARBALL" | tar -xJ -C /opt
ENV PATH=/opt/flutter/bin:/opt/flutter/bin/cache/dart-sdk/bin:\$PATH
RUN git config --global --add safe.directory '*' \\
 && flutter config --no-analytics \\
 && flutter --version \\
 && flutter precache --universal --no-linux --no-web
CONTAINERFILE
  podman build --platform "$PLATFORM" -t "$IMAGE" "$context"
fi

if [[ "$mode" == verify ]]; then
  test_cmd="flutter test $GOLDENS"
else
  test_cmd="flutter test --update-goldens $GOLDENS"
fi

echo "linux-goldens: $mode in $IMAGE"
status=0
podman run --rm --platform "$PLATFORM" -v "$PWD":/app -v relay-flutter-pub-cache:/root/.pub-cache -w /app "$IMAGE" \
  bash -lc "git config --global --add safe.directory '*'; flutter --version && flutter pub get --enforce-lockfile && $test_cmd" ||
  status=$?

# The container rewrote .dart_tool/package_config.json with its own paths; restore the
# host's so local `flutter analyze` and `flutter test` keep working.
if command -v flutter >/dev/null 2>&1; then
  flutter pub get --enforce-lockfile >/dev/null
fi

if [[ "$status" -ne 0 ]]; then
  echo "linux-goldens: $mode FAILED in $IMAGE (exit $status)" >&2
  exit "$status"
fi
echo "linux-goldens: $mode passed in $IMAGE"
