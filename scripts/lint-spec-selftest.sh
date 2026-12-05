#!/usr/bin/env bash
# Self-test of the specification lint (.github/AGENTS.md, "Tiers, jobs and gates"). Plants a violation in a copy of
# docs/openapi.yaml: an operation without a 4XX answer, which redocly.yaml's recommended-strict makes an error where
# plain recommended only warns. The lint must exit 1 and report that error at the planted operation.
#   REDOCLY=@redocly/cli@2.87.0 scripts/lint-spec-selftest.sh
# Exit 1: the lint gave a wrong answer. Exit 2: the self-test could not run.
set -uo pipefail
cannot() { echo "lint-spec-selftest: $*" >&2; exit 2; }
cd "$(dirname "$0")/.." || cannot "could not enter the repository"
[ -n "${REDOCLY:-}" ] || cannot "set REDOCLY to the pinned package, as .github/workflows/test.yml does"
dir=$(mktemp -d) || cannot "could not create a temporary directory"
trap 'rm -rf "$dir"' EXIT

cat > "$dir/plant" <<'EOF'
  /planted:
    get:
      operationId: planted
      summary: An operation without a 4XX answer
      security: []
      responses:
        "200": { description: Planted }
EOF
sed "/^paths:\$/r $dir/plant" docs/openapi.yaml > "$dir/planted.yaml" && grep -q '^  /planted:$' "$dir/planted.yaml" ||
  cannot "could not plant the violation"

npx --yes "$REDOCLY" lint --format=json "$dir/planted.yaml" > "$dir/report.json" 2> "$dir/log"
got=$?
node -e '
  let report;
  try { report = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8")); } catch { process.exit(2); }
  const found = report.problems.some((p) => p.ruleId === "operation-4xx-response" && p.severity === "error"
    && p.location.some((l) => l.pointer === "#/paths/~1planted/get/responses"));
  process.exit(found ? 0 : 1);
' "$dir/report.json" 2>/dev/null
found=$?
if [ "$found" -ne 0 ] && [ "$found" -ne 1 ]; then
  cat "$dir/log"
  cannot "the lint wrote no report (exit $got)"
fi
if [ "$got" -ne 1 ] || [ "$found" -ne 0 ]; then
  cat "$dir/log" "$dir/report.json"
  echo "lint-spec-selftest: planted spec: exit $got, expected 1 with an operation-4xx-response error at /planted" >&2
  exit 1
fi
echo "lint-spec-selftest: planted spec: exit 1 with an operation-4xx-response error, as expected"
