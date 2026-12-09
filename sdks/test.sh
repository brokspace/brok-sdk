#!/usr/bin/env bash
# Tests one SDK and runs the conformance suite against it, with the runtime on PATH.
#   cargo build --examples && sdks/test.sh python|typescript|java
set -euo pipefail
cd "$(dirname "$0")/.."
suite=target/debug/examples/conformance

case "${1:-}" in
python)
    export PYTHONPATH=sdks/python/src PYTHONDONTWRITEBYTECODE=1
    # A bare name: the suite starts it itself, on Windows too.
    python=python
    command -v python >/dev/null || python=python3
    "$python" --version
    "$python" -m unittest discover -s sdks/python/tests
    "$suite" "$python" sdks/python/tests/conformance_shard.py
    ;;
typescript)
    node --version
    (cd sdks/typescript && npm ci --no-audit --no-fund && npm run build && npm test)
    "$suite" node sdks/typescript/test/conformance-shard.mjs
    ;;
java)
    mvn -B -ntp -q -f sdks/java/pom.xml verify
    separator=:
    case "$(uname -s)" in MINGW* | MSYS* | CYGWIN*) separator=';' ;; esac
    "$suite" java -cp "sdks/java/target/classes${separator}sdks/java/target/test-classes" \
        org.brokspace.sdk.ConformanceShard
    ;;
*)
    echo "usage: sdks/test.sh python|typescript|java" >&2
    exit 2
    ;;
esac
