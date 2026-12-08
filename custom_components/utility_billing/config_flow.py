"""Setup in the user interface, or taken over from yaml."""

from __future__ import annotations

from typing import Any

import aiohttp
import voluptuous as vol

from homeassistant.config_entries import ConfigFlow, ConfigFlowResult
from homeassistant.helpers.selector import SelectSelector, SelectSelectorConfig, ThemeSelector, ThemeSelectorConfig

from . import Service
from .const import CONF_ROLE, CONF_SOCKET, CONF_THEME, DEFAULT_SOCKET, DOMAIN, LANDLORD, ROLES

SCHEMA = vol.Schema(
    {
        vol.Required(CONF_ROLE, default=LANDLORD): SelectSelector(
            SelectSelectorConfig(options=ROLES, translation_key=CONF_ROLE)
        ),
        vol.Required(CONF_SOCKET, default=DEFAULT_SOCKET): str,
        vol.Optional(CONF_THEME): ThemeSelector(ThemeSelectorConfig()),
    }
)


async def _check(data: dict[str, Any]) -> str | None:
    """What is wrong with the socket, if anything."""
    service = Service(data[CONF_SOCKET], data[CONF_ROLE])
    try:
        async with service.request("GET", "/state", timeout=aiohttp.ClientTimeout(total=10)) as response:
            response.raise_for_status()
            role = (await response.json())["role"]
    except (aiohttp.ClientError, OSError, TimeoutError, ValueError, KeyError, TypeError):
        return "cannot_connect"
    finally:
        await service.close()
    return None if role == data[CONF_ROLE] else "wrong_role"


class UtilityBillingFlow(ConfigFlow, domain=DOMAIN):
    """One entry per instance."""

    VERSION = 1

    async def async_step_user(self, user_input: dict[str, Any] | None = None) -> ConfigFlowResult:
        """Ask for role and socket."""
        errors = {}
        if user_input is not None:
            if error := await _check(user_input):
                errors["base"] = error
            else:
                return await self._create(user_input)
        return self.async_show_form(
            step_id="user", data_schema=self.add_suggested_values_to_schema(SCHEMA, user_input), errors=errors
        )

    async def async_step_import(self, data: dict[str, Any]) -> ConfigFlowResult:
        """Yaml wins over an existing entry. The service may still be starting, so nothing is checked."""
        await self.async_set_unique_id(DOMAIN)
        self._abort_if_unique_id_configured(updates=dict(data))
        return await self._create(data)

    async def _create(self, data: dict[str, Any]) -> ConfigFlowResult:
        await self.async_set_unique_id(DOMAIN)
        self._abort_if_unique_id_configured()
        return self.async_create_entry(title="Nebenkosten", data=dict(data))
