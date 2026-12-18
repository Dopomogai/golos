#!/bin/zsh
# Source-only preview. No installation, background service or saved provider change.
set -eu
cd "${0:A:h}"
root="$(git rev-parse --path-format=absolute --git-common-dir)"
python="${GOLOS_PYTHON:-${root:h}/.venv/bin/python}"
export GOLOS_HELIUM="$PWD/helium/target/debug/golos-helium"
export GOLOS_AGY="${GOLOS_AGY:-$PWD/helium/target/bin/agy}"
if [[ ! -x "$GOLOS_AGY" ]]; then
    export GOLOS_AGY="$(command -v agy || true)"
fi
if [[ ! -x "$python" || ! -x "$GOLOS_AGY" || ! -x "$GOLOS_HELIUM" ]]; then
    echo "Missing Python, agy or Rust helper. See helium/README.md." >&2
    exit 1
fi
echo "Golos · Gemini Helium Low · Antigravity"
echo "Затисніть fn, продиктуйте й відпустіть. Esc скасовує вставку."
echo "До Google надходять аудіо, словник, підтверджені правки й дозволений текстовий контекст."
if [[ "${GOLOS_WINDOW:-0}" == "1" ]]; then
    echo "Увімкнено знімок активного вікна, якщо доступного тексту бракує."
else
    echo "Знімки екрана вимкнено."
fi
if [[ "${1:-}" == "--check" ]]; then
    "$GOLOS_AGY" --version
    exec "$python" -c 'from dictate.permissions import check_all; from dictate.app import AppController; print(check_all())'
fi
exec "$python" -m dictate
