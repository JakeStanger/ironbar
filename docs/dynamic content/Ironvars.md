Ironvars are a form of reactive value which can be used as variables in your configuration
on any property which takes a [dynamic value](/dynamic-content/dynamic-values). 
When their value changes, all references to it update immediately, avoiding the need to reload or poll.

They are designed to allow scripts (either external or internal via Lua) to 'push' values back into the bar.
This is especially useful where you might have a longer-running script.
For example, a script that fetches the weather every 15 minutes can push the result into an ironvar,
and every label using it updates when it arrives.

### Keys & Values

Key can consist of ASCII letters, digits, `-` and `_` only.

A value can be any UTF-8 string. Ironvars have no other types:
numbers and booleans are stored as text.
They are interpreted only where they are used (see [dynamic booleans](/dynamic-content/dynamic-values#dynamic-boolean)).

Reference values using `#` before the variable name, e.g. `#my_variable`.
To write a literal `#`, use `##`. You only need this outside `{{scripts}}`.

```corn
{
  end = [
    { type = "label" label = "Weather: #weather_cond | #weather_temp" }
  ]
}
```

The name ends at the first character that isn't allowed in a key,
so you can put punctuation right after a reference (`#temp°C`, `(#count)`).

You can reference variables that have not been set yet.
This automatically creates it with an empty string value.
Nothing will be rendered until it has a real value.

## Setting values

You can set variables from several places:

- **The CLI**, using [`ironbar var set`](/dynamic-content/ipc#var-set):
  ```shell
  ironbar var set weather_temp "12°C"
  ```
- **The IPC socket directly**, by sending a `var` `set` command as JSON.
- **Lua**, using [`ironbar:var_set(key, value)`](/dynamic-content/lua#ironbarvar_setkey-value).
- **Your config**, using [`ironvar_defaults`](/configuration/top-level-options#ironvar_defaults) to give a variable a value on startup.

Setting a variable creates it if it doesn't exist and replaces its value if it does.
There is no way to delete a variable or clear it back to "unset".
To blank it, set it to an empty string.

Values live only in memory, so they are lost when Ironbar exits.
Use `ironvar_defaults` or a startup script to set them again on launch.

## Reading values

Outside of config references, ironvars can be read in all the same places they can be set:

- **The CLI**, using [`ironbar var get`](/dynamic-content/ipc#var-get):
  ```shell
  ironbar var get weather_temp
  ```
- **The IPC socket directly**, by sending a `var` `get` command as JSON.
- **Lua**, using [`ironbar:var_get(key)`](/dynamic-content/lua#ironbarvar_getkey).

## Built-in Ironvars

Some modules (such as `sys_info`) expose their values over the Ironvar interface,
allowing you to build custom interfaces and integrate into scripts.
These present their values inside read-only namespaces.

Some examples below:

```shell
ironbar var list
ironbar var list sysinfo
ironbar var list sysinfo.disk_percent
ironbar var get sysinfo.disk_percent./home
ironbar var get sysinfo.disk_percent.mean
ironbar var get sysinfo.memory_percent 
```

A namespace only exists once the attached client is initialised.
If no `sys_info` module is configured, for example, there is no `sysinfo` namespace.
Values are fetched when you read them, so you always get current data.
Namespaced variables are read-only.
