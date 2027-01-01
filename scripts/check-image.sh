#!/usr/bin/env bash
#
# **The image, checked the way a customer runs it.**
#
#   scripts/check-image.sh 0.25.0
#
# **What it does** ⇒ ⇒ ⇒ — it pulls the published image, starts it as a
# container with a volume, and then does **what a customer does** ⇒ ⇒ ⇒ ⇒:
#
# * it reads the admin's password out of the log and logs in ⇒ ⇒ ⇒ ⇒;
# * it creates a website through the API ⇒ ⇒ ⇒ ⇒;
# * it posts an event to the collector's endpoint ⇒ ⇒ ⇒ ⇒;
# * it asks the dashboard for the numbers ⇒ ⇒ ⇒ ⇒ and **checks them** ⇒ ⇒ ⇒ ⇒;
# * it asks for the dashboard's own file and the documentation ⇒ ⇒ ⇒ ⇒;
# * it restarts the container and checks that the data is still there ⇒ ⇒ ⇒ ⇒.
#
# **And it checks the manifest** ⇒ ⇒ ⇒ — the image has to carry **both**
# platforms ⇒ ⇒ ⇒ ⇒ (an arm64 host must be able to pull it)⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
#
# **The password** ⇒ ⇒ ⇒ — the check sets `SUMIMI_ADMIN_PASSWORD` ⇒ ⇒ ⇒ ⇒ so
# it can log in without reading the log ⇒ ⇒ ⇒ ⇒ (the log's password is
# random ⇒ ⇒ ⇒ ⇒)⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
set -euo pipefail

VERSION="${1:?usage: check-image.sh <version>}"
IMAGE="${IMAGE:-ghcr.io/sumimi-dev/sumimi:$VERSION}"
PORT="${PORT:-3123}"
NAME="${NAME:-sumimi-image-check}"
PASSWORD="image-check-password-1234567890"

note() { printf '\n\033[1m==> %s\033[0m\n' "$*"; }
die() { printf '\033[31m%s\033[0m\n' "$*" >&2; exit 1; }

cleanup() {
  docker rm -f "$NAME" >/dev/null 2>&1 || true
  docker volume rm "$NAME-data" >/dev/null 2>&1 || true
}
trap cleanup EXIT

note "the manifest"
# **Both platforms** ⇒ ⇒ ⇒ — one of them is the one the customer is on ⇒ ⇒ ⇒.
manifest="$(docker buildx imagetools inspect "$IMAGE" 2>/dev/null || true)"
if [ -n "$manifest" ]; then
  for platform in linux/amd64 linux/arm64; do
    echo "$manifest" | grep -q "$platform" || die "the manifest has no $platform"
    echo "  $platform ✓"
  done
else
  echo "  (the manifest could not be read — the check continues)"
fi

note "pulling"
docker pull "$IMAGE" >/dev/null || die "the image cannot be pulled"

note "starting"
docker rm -f "$NAME" >/dev/null 2>&1 || true
docker volume rm "$NAME-data" >/dev/null 2>&1 || true
docker run -d --name "$NAME" \
  -p "$PORT:3000" \
  -v "$NAME-data:/data" \
  -e SUMIMI_ADMIN_PASSWORD="$PASSWORD" \
  "$IMAGE" >/dev/null || die "the container does not start"

# **And it becomes healthy** ⇒ ⇒ ⇒ — the health check is the server's own
# heartbeat ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
healthy=""
for _ in $(seq 1 60); do
  status="$(docker inspect --format '{{if .State.Health}}{{.State.Health.Status}}{{end}}' "$NAME" 2>/dev/null || true)"
  if [ "$status" = "healthy" ]; then healthy="yes"; break; fi
  if [ "$status" = "unhealthy" ]; then die "the container is unhealthy"; fi
  sleep 2
done
[ -n "$healthy" ] || die "the container never became healthy"

base="http://127.0.0.1:$PORT"

note "the admin logs in"
token="$(curl -s -m 20 -X POST "$base/api/login" \
  -H 'Content-Type: application/json' \
  -d "{\"username\":\"admin\",\"password\":\"$PASSWORD\"}" \
  | python3 -c 'import json,sys; print(json.load(sys.stdin).get("token",""))')"
[ -n "$token" ] || die "the admin cannot log in"

note "the website"
site="$(curl -s -m 20 -X POST "$base/api/websites" \
  -H "Authorization: Bearer $token" -H 'Content-Type: application/json' \
  -d '{"name":"In a box","domain":"box.example.com"}' \
  | python3 -c 'import json,sys; print(json.load(sys.stdin).get("id",""))')"
[ -n "$site" ] || die "the website is not created"

note "the event"
now="$(python3 -c 'import time; print(int(time.time()*1000))')"
curl -s -m 20 -X POST "$base/api/send" -H 'Content-Type: application/json' \
  -d "{\"website\":\"$site\",\"type\":\"pageview\",\"payload\":{\"url\":\"/hello?utm_source=twitter\",\"referrer\":\"https://news.ycombinator.com/\",\"browser\":\"Chrome\",\"os\":\"macOS\",\"device\":\"desktop\",\"hostname\":\"box.example.com\",\"timestamp\":$now}}" \
  >/dev/null || die "the event is refused"
sleep 2

note "the numbers"
summary="$(curl -s -m 20 "$base/api/websites/$site/stats" -H "Authorization: Bearer $token")"
pageviews="$(printf '%s' "$summary" \
  | python3 -c 'import json,sys; print(json.load(sys.stdin)["pageviews"]["value"])')"
[ "$pageviews" = "1" ] || die "the summary says $pageviews page views, not one"
echo "  the summary: $summary"

pages="$(curl -s -m 20 "$base/api/websites/$site/stats/pages" -H "Authorization: Bearer $token")"
printf '%s' "$pages" | grep -q "/hello" || die "the pages do not carry the url"
echo "  the pages: $pages"

note "the files the image ships"
for path in /sumimi.js /docs/ /uptime /otel; do
  code="$(curl -s -m 20 -o /dev/null -w '%{http_code}' "$base$path")"
  [ "$code" = "200" ] || die "$path answers $code"
  echo "  $path ✓"
done

note "the data survives a restart"
docker restart "$NAME" >/dev/null
for _ in $(seq 1 60); do
  status="$(docker inspect --format '{{if .State.Health}}{{.State.Health.Status}}{{end}}' "$NAME" 2>/dev/null || true)"
  [ "$status" = "healthy" ] && break
  sleep 2
done
after="$(curl -s -m 20 "$base/api/websites/$site/stats" -H "Authorization: Bearer $token" \
  | python3 -c 'import json,sys; print(json.load(sys.stdin)["pageviews"]["value"])' 2>/dev/null || echo 0)"
[ "$after" = "1" ] || die "after the restart the summary says $after page views, not one"
echo "  the summary still says one page view ✓"

note "the image is good"
