"""Connects Home Assistant with the billing service: panel, requests and meter values.

All billing happens in the service. It listens on one socket for the landlord and one for the tenants, so the socket
an instance can reach decides what it may do.
"""

from __future__ import annotations

from datetime import timedelta
from decimal import Decimal, InvalidOperation
import logging
from urllib.parse import quote

import aiohttp
from aiohttp import web
import voluptuous as vol
from yarl import URL

from homeassistant.components import frontend, panel_custom
from homeassistant.components.http import KEY_HASS, KEY_HASS_USER, HomeAssistantView
from homeassistant.config_entries import SOURCE_IMPORT, ConfigEntry
from homeassistant.core import HomeAssistant, State
from homeassistant.helpers import config_validation as cv
from homeassistant.helpers.event import async_track_time_interval
from homeassistant.helpers.typing import ConfigType

from .const import CONF_ROLE, CONF_SOCKET, CONF_THEME, DEFAULT_SOCKET, DOMAIN, LANDLORD, ROLES

_LOGGER = logging.getLogger(__name__)

PANEL = "nebenkosten"
INTERVAL = timedelta(minutes=1)
SOURCES = ("heating", "hot_water", "household", "landlord", "pump")

FORWARD_REQUEST = ("Content-Type", "If-None-Match")
FORWARD_RESPONSE = (
    "Cache-Control",
    "Content-Disposition",
    "Content-Type",
    "ETag",
    "X-Content-Type-Options",
)

CONFIG_SCHEMA = vol.Schema(
    {
        DOMAIN: vol.Schema(
            {
                vol.Required(CONF_ROLE): vol.In(ROLES),
                vol.Optional(CONF_SOCKET, default=DEFAULT_SOCKET): cv.string,
                vol.Optional(CONF_THEME, default=""): cv.string,
            }
        )
    },
    extra=vol.ALLOW_EXTRA,
)


class Service:
    """The billing service behind its socket."""

    def __init__(self, socket: str, role: str) -> None:
        self.role = role
        self._session = aiohttp.ClientSession(
            connector=aiohttp.UnixConnector(path=socket),
            timeout=aiohttp.ClientTimeout(total=120, connect=10),
        )

    def request(self, method: str, path: str, **kwargs):
        """Start a request. The host name means nothing on a socket."""
        url = URL.build(scheme="http", host="utility-bill", path=path, query=kwargs.pop("query", {}))
        return self._session.request(method, url, **kwargs)

    async def close(self) -> None:
        """Close all connections."""
        await self._session.close()


async def async_setup(hass: HomeAssistant, config: ConfigType) -> bool:
    """Set up routes, which Home Assistant cannot remove again, and take over yaml."""
    hass.http.register_view(PanelView)
    hass.http.register_view(ApiView)
    if DOMAIN in config:
        hass.async_create_task(
            hass.config_entries.flow.async_init(DOMAIN, context={"source": SOURCE_IMPORT}, data=config[DOMAIN])
        )
    return True


async def async_setup_entry(hass: HomeAssistant, entry: ConfigEntry) -> bool:
    """Show the panel and, for the landlord, start to send meter values."""
    service = Service(entry.data[CONF_SOCKET], entry.data[CONF_ROLE])
    landlord = service.role == LANDLORD
    try:
        await panel_custom.async_register_panel(
            hass,
            frontend_url_path=PANEL,
            webcomponent_name="ha-utility-bill",
            module_url=f"/{DOMAIN}/panel.js",
            sidebar_title="Nebenkosten",
            sidebar_icon="mdi:receipt-text",
            require_admin=landlord,
            config={"theme": entry.data.get(CONF_THEME, "")},
        )
    except Exception:
        await service.close()
        raise
    hass.data[DOMAIN] = service
    if landlord:
        reporter = Reporter(hass, service)
        entry.async_on_unload(async_track_time_interval(hass, reporter.report, INTERVAL))
    return True


async def async_unload_entry(hass: HomeAssistant, entry: ConfigEntry) -> bool:
    """Remove the panel."""
    frontend.async_remove_panel(hass, PANEL)
    await hass.data.pop(DOMAIN).close()
    return True


# ---- requests ----


async def _forward(request: web.Request, path: str, user: str | None) -> web.Response:
    service: Service | None = request.app[KEY_HASS].data.get(DOMAIN)
    headers = {key: request.headers[key] for key in FORWARD_REQUEST if key in request.headers}
    if user is not None:
        headers["X-User"] = quote(user)
    # the signature is for Home Assistant only
    query = {key: value for key, value in request.query.items() if key != "authSig"}
    try:
        if service is None:
            raise ConnectionError("not set up")
        async with service.request(
            request.method,
            path,
            query=query,
            headers=headers,
            data=request.content if request.can_read_body else None,
        ) as response:
            return web.Response(
                status=response.status,
                body=await response.read(),
                headers={key: response.headers[key] for key in FORWARD_RESPONSE if key in response.headers},
            )
    except (aiohttp.ClientError, OSError, TimeoutError) as error:
        _LOGGER.warning("Billing service is not reachable: %s", error)
        return web.json_response(
            {"error": "Der Abrechnungsdienst ist gerade nicht erreichbar. Bitte später erneut versuchen."},
            status=502,
        )


class PanelView(HomeAssistantView):
    """Code of the panel, browsers load it without a login."""

    url = f"/{DOMAIN}/panel.js"
    name = f"{DOMAIN}:panel"
    requires_auth = False

    async def get(self, request: web.Request) -> web.Response:
        """Send the panel that belongs to the running service."""
        return await _forward(request, "/panel.js", None)


class ApiView(HomeAssistantView):
    """Everything else, only for logged in users."""

    url = f"/api/{DOMAIN}/{{path:[A-Za-z0-9/_-]+}}"
    name = f"api:{DOMAIN}"

    async def _handle(self, request: web.Request, path: str) -> web.Response:
        service: Service | None = request.app[KEY_HASS].data.get(DOMAIN)
        user = request[KEY_HASS_USER]
        if service is not None and service.role == LANDLORD and not user.is_admin:
            return web.json_response({"error": "Nur für Administratoren."}, status=403)
        return await _forward(request, f"/{path}", user.name or "")

    get = post = put = delete = _handle


# ---- meter values ----


def _number(state: State | None) -> str | None:
    """Plain decimal text, None while there is no usable value."""
    try:
        value = Decimal(state.state)
    except (AttributeError, InvalidOperation):
        return None
    return format(value, "f") if value.is_finite() and value >= 0 else None


def _unit(state: State) -> str:
    return state.attributes.get("unit_of_measurement") or ""


class Reporter:
    """Sends the entities that were chosen in the panel."""

    def __init__(self, hass: HomeAssistant, service: Service) -> None:
        self._hass = hass
        self._service = service
        self._busy = False
        self._problem: str | None = None

    async def report(self, _now=None) -> None:
        """Send once. Meters only count up, so a missed report loses nothing."""
        if self._busy:
            return
        self._busy = True
        try:
            problem = await self._send()
        except (aiohttp.ClientError, OSError, TimeoutError, ValueError) as error:
            problem = f"Billing service is not reachable: {error}"
        finally:
            self._busy = False
        # once per problem, not every minute
        if problem and problem != self._problem:
            _LOGGER.warning("%s", problem)
        elif self._problem and not problem:
            _LOGGER.info("Meter values are sent again")
        self._problem = problem

    async def _send(self) -> str | None:
        async with self._service.request("GET", "/entities") as response:
            response.raise_for_status()
            entities = await response.json()

        # the price drives the whole bill, also for meters read by hand, so send it even without sensors
        if not entities.get("price"):
            return None
        price_state = self._hass.states.get(entities["price"])
        price = _number(price_state)
        if price is None:
            return f"Electricity price {entities['price']} has no value, meter values wait"

        wanted = [(source, entity) for source in SOURCES for entity in entities.get(source, [])]
        values = []
        for source, entity in wanted:
            state = self._hass.states.get(entity)
            if (value := _number(state)) is not None:
                values.append({"source": source, "entity": entity, "value": value, "unit": _unit(state)})
        async with self._service.request(
            "POST", "/energy", json={"price": price, "price_unit": _unit(price_state), "values": values}
        ) as response:
            if response.status >= 400:
                return f"Billing service refused the meter values: {await response.text()}"
        return None
