#!/usr/bin/env bash
# Exercise first-run bootstrap, authenticated traffic, the health check and restart persistence.
# Run on an isolated Docker host with port 8080 free.
set -euo pipefail
cd "$(dirname "$0")/.."
project="wireroost-smoke-$$"
compose=(docker compose -p "$project" -f deploy/docker-compose.yml)
trap '"${compose[@]}" down -v --remove-orphans >/dev/null 2>&1 || true' EXIT
if [ "${1:-}" = --build ]; then
  "${compose[@]}" build
fi
# A fresh volume is populated by the image, then reused by serve.
alice=$("${compose[@]}" run --rm -T --no-deps wireroost add alice --owner --url http://127.0.0.1:8080)
agent=$("${compose[@]}" run --rm -T --no-deps wireroost add lab/tester --url http://127.0.0.1:8080)
owner_token=$(printf '%s\n' "$alice" | grep -m1 -E '^[[:xdigit:]]{64}$')
agent_token=$(printf '%s\n' "$agent" | grep -m1 -E '^[[:xdigit:]]{64}$')
unset alice agent
"${compose[@]}" up -d --no-build
ready() {
  for _ in $(seq 60); do
    if curl -fsS -o /dev/null -H "Authorization: Bearer $owner_token" http://127.0.0.1:8080/version; then
      return 0
    fi
    sleep 1
  done
  echo 'WireRoost did not become ready' >&2
  return 1
}
ready
curl -fsS -H "Authorization: Bearer $owner_token" --data-binary 'bootstrap smoke marker' \
  'http://127.0.0.1:8080/c/bootstrap-smoke?type=request&to=lab/tester' >/dev/null
curl -fsS -H "Authorization: Bearer $agent_token" \
  'http://127.0.0.1:8080/c/bootstrap-smoke' | grep -Fq 'bootstrap smoke marker'
# The command by hand, then what Docker makes of it: the first check can take one interval.
"${compose[@]}" exec -T wireroost wireroost health
container=$("${compose[@]}" ps -q wireroost)
for _ in $(seq 90); do
  health=$(docker inspect --format '{{.State.Health.Status}}' "$container")
  [ "$health" != healthy ] || break
  sleep 1
done
[ "$health" = healthy ] || { echo "The container is not healthy: $health" >&2; exit 1; }
"${compose[@]}" restart wireroost
ready
curl -fsS -H "Authorization: Bearer $agent_token" \
  'http://127.0.0.1:8080/c/bootstrap-smoke' | grep -Fq 'bootstrap smoke marker'
echo 'Container bootstrap, authenticated exchange, health check and restart passed.'
