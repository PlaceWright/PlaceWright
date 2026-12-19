#!/usr/bin/env bash
# Runs the Postgres and Redis tests against throwaway servers in Docker, then
# removes them: bash scripts/db-check.sh [extra nextest arguments]
# Needs Docker running and cargo-nextest. The servers listen on 127.0.0.1 only, on
# ports the system picks, with a password made for this run and kept nowhere.
set -euo pipefail
cd "$(dirname "$0")/.."

run_id="$$-$RANDOM"
postgres="placewright-test-postgres-$run_id"
redis="placewright-test-redis-$run_id"
password="test-$RANDOM$RANDOM$RANDOM"

cleanup() {
    docker rm -f -v "$postgres" "$redis" >/dev/null 2>&1 || true
}
trap cleanup EXIT

docker run -d --rm --name "$postgres" -p 127.0.0.1::5432 \
    -e POSTGRES_PASSWORD="$password" -e POSTGRES_DB=placewright \
    postgres:17-alpine >/dev/null
docker run -d --rm --name "$redis" -p 127.0.0.1::6379 \
    redis:7-alpine redis-server --requirepass "$password" --save '' --appendonly no >/dev/null

port_of() { docker port "$1" "$2" | head -n 1 | sed 's/.*://'; }
postgres_port=$(port_of "$postgres" 5432/tcp)
redis_port=$(port_of "$redis" 6379/tcp)

# Waits for each server to take connections.
for _ in $(seq 1 60); do
    if docker exec "$postgres" pg_isready -U postgres -d placewright >/dev/null 2>&1; then break; fi
    sleep 1
done
for _ in $(seq 1 60); do
    if docker exec "$redis" redis-cli -a "$password" --no-auth-warning ping 2>/dev/null | grep -q PONG; then break; fi
    sleep 1
done

export PLACEWRIGHT_TEST_POSTGRES="postgres://postgres:$password@127.0.0.1:$postgres_port/placewright"
export PLACEWRIGHT_TEST_REDIS="redis://:$password@127.0.0.1:$redis_port"
cargo nextest run -p placewright-netstore "$@"
# Two game servers, each a process, through the Redis server.
cargo nextest run -p placewright-server --test place through_redis
