#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin" "$tmp/home" "$tmp/project"
cat > "$tmp/bin/curl" <<'SH'
#!/usr/bin/env bash
set -eu
cat > "$CAPTURE"
printf '%s\n' '{"success":true}'
SH
chmod +x "$tmp/bin/curl"

for copies in 4 65536; do
  session="sample-$copies"
  input="$tmp/project/$session.jsonl"
  capture="$tmp/$session.payload"
  jq -nc --argjson copies "$copies" \
    '{type:"user",message:{content:("ab中\n" * $copies + "end")}},
     {type:"assistant",message:{content:" ok "}}' > "$input"
  # Use a stub transport even if a real Refine service is running nearby.
  env -i PATH="$tmp/bin:$PATH" HOME="$tmp/home" TMPDIR="$tmp" CAPTURE="$capture" \
    bash "$here/import_claude_code.sh" import --root "$tmp/project" --session "$input" \
    > "$tmp/status"
  grep -Fq 'imported=1 skipped=0 failed=0' "$tmp/status"
  jq -e --argjson copies "$copies" --arg session "$session" '
    .content == ("Human: " + ("ab中\n" * $copies) + "end\nAssistant: ok") and
    .url == ("claude-code://session/" + $session) and
    .title == ("Claude Code Session " + $session) and .source == "claude_code" and
    (.idempotency_key | length == 64) and (.captured_at | length > 0)
  ' "$capture" >/dev/null
  printf 'PASS: synthetic conversation (%d repetitions)\n' "$copies"
done
