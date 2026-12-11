#!/bin/sh
# Local test setup in podman: postgres, the service as built for production, and the dev server
# standing in for Home Assistant and WebDAV. Photos and PDFs live in a volume next to the database.
#   panel/dev/pod.sh up      build and start, then open http://127.0.0.1:8199/ (?role=tenant, ?dark)
#   panel/dev/pod.sh logs    follow the service
#   panel/dev/pod.sh down    stop, keep the database
#   panel/dev/pod.sh reset   stop and forget the database
set -eu
cd "$(dirname "$0")/../.."
POD=utility-bill-dev
PORT=${PORT:-8199}

down() { podman pod rm -f "$POD" >/dev/null 2>&1 || true; }

case "${1:-up}" in
up)
  (cd panel && npm run build)
  podman build -t ha_utility_bill:local .
  down
  podman volume create --ignore "$POD-db" >/dev/null
  podman volume create --ignore "$POD-sock" >/dev/null
  podman volume create --ignore "$POD-dav" >/dev/null
  podman pod create --name "$POD" -p "127.0.0.1:$PORT:8199" >/dev/null
  podman run -d --pod "$POD" --name "$POD-db" -e POSTGRES_HOST_AUTH_METHOD=trust \
    -v "$POD-db:/var/lib/postgresql/data" docker.io/library/postgres:17 >/dev/null
  podman run -d --pod "$POD" --name "$POD-web" -e HOST=0.0.0.0 -e DAV_DIR=/dav-data \
    -v "$PWD/panel:/panel:ro" -v "$POD-sock:/run/utility-bill" -v "$POD-dav:/dav-data" \
    docker.io/library/node:24-slim node /panel/dev/server.mjs /run/utility-bill/landlord/service.sock /run/utility-bill/tenant/service.sock >/dev/null
  until podman exec "$POD-db" pg_isready -U postgres >/dev/null 2>&1; do sleep 1; done
  podman run -d --pod "$POD" --name "$POD-service" \
    -e DATABASE_URL=postgres://postgres@127.0.0.1/postgres \
    -e WEBDAV_URL=http://127.0.0.1:8199/dav -e WEBDAV_USERNAME=dev -e WEBDAV_TOKEN=dev \
    -v "$POD-sock:/run/utility-bill" ha_utility_bill:local >/dev/null
  echo "Vermieter: http://127.0.0.1:$PORT/   Mieter: http://127.0.0.1:$PORT/?role=tenant"
  ;;
logs) podman logs -f "$POD-service" ;;
down) down ;;
reset) down; podman volume rm -f "$POD-db" "$POD-sock" "$POD-dav" >/dev/null ;;
*) echo "usage: $0 up|logs|down|reset" >&2; exit 1 ;;
esac
