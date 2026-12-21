By default, you get a single bar at the bottom of all your screens.
To change that, you'll need a config file.

This page details putting together the skeleton for your config to get you to a stage where you can start configuring
modules.
It may look long and overwhelming, but that is just because the bar supports a lot of scenarios!

If you want to see some ready-to-go config files check
the [examples folder](https://github.com/JakeStanger/ironbar/tree/master/examples) and the example pages in the sidebar.

The examples make use of [Nerd Fonts](https://www.nerdfonts.com/#home) for displaying symbols.

> [!TIP]
> You can run the built-in example configs and themes using the `--config` and `--theme` flags:
>
> ```sh
> ironbar --config desktop --theme minimal
> ```

## 1. Create config file

The config file lives inside the `ironbar` directory in your `XDG_CONFIG_DIR`, which is usually `~/.config/ironbar`.

Alternatively, you can use a system-level config in `/etc/ironbar/` to set a default config for all users on the machine.

Ironbar supports a range of configuration formats, so you can pick your favourite:

- `config.json`
- `config.toml`
- `config.yaml`
- `config.corn` (Includes variable support for re-using blocks.
  See [here](https://github.com/jakestanger/corn) for info)

You can also override the default config path using the `IRONBAR_CONFIG` environment variable, or the `--config` CLI argument.

A hosted schema is available for the latest Git version and each versioned release.
JSON and YAML both support schema checking by adding the `$schema` key 
to the top level of your config.

- master: `https://f.ironb.ar/schema.json`
- release: `https://f.ironb.ar/schema-v0.19.1.json` 

## 2. Pick your use-case

Ironbar gives you a few ways to configure the bar to suit your needs.
This allows you to keep your config simple and relatively flat if your use-case is simple,
and make it more complex if required.

### a) I want the same bar across all monitors

Place the bar config inside the top-level object. This is automatically applied to each of your monitors.

```corn
{
  position = "bottom"
  height = 42
  start = []
  center = []
  end = []
}
```

> [!NOTE]
> Do not specify a `monitors` key in your config for this scenario.
> Other [top-level options](/configuration/top-level-options) apply at the same level as [bar-level options](/configuration/bar-level-options).

### b) I want my config to differ across one or more monitors

Create a map/object called `monitors` inside the top-level object.
Each of the map's keys should be an output name of description,
and each value should be an object containing the bar config.

Output names can be supplied in two formats:

  - Connector names (`DP-1`, `HDMI-2`)
  - Descriptions (`ASUSTek COMPUTER INC PA278QV M4LMQS060475`).

> [!TIP]
> To find your output names, run `wayland-info | grep wl_output -A1`.
> 
> For descriptions, a`starts_with` is applied allowing you specify only a prefix if convenient.

```corn
{
  monitors.DP-1.start = []
  monitors.DP-2 = {
    position = "bottom"
    height = 30
    start = []
  }
}
```

 You can optionally define a top-level "default" config to use for unspecified monitors.
 Alternatively, leave the top-level `start`, `center` and `end` keys null to hide bars on unspecified monitors.

```corn
{
  center = [ { type = "clock" } ]
 
  // override default config for DP-2 only
  monitors.DP-2.center = [ { type = "focused" } ]
}
```

See [here](/configuration/top-level-options#monitors-single) for the relevant config documentation.

### c) I want one or more monitors to have multiple bars

Create a map/object called `monitors` inside the top-level object.
Each of the map's keys should be an output name.
If you want the screen to have multiple bars, use an array of bar config objects.
If you want the screen to have a single bar, use an object.

Output names can be supplied in two formats:

- Connector names (`DP-1`, `HDMI-2`)
- Descriptions (`ASUSTek COMPUTER INC PA278QV M4LMQS060475`).
  A `starts_with` is applied allowing you to omit part of the description if convenient.

> [!TIP]
> To find your output names, run `wayland-info | grep wl_output -A1`.
> 
> For descriptions, a`starts_with` is applied allowing you specify only a prefix if convenient.

```corn
{
  monitors.DP-1 = [
    { start = [] }
    { position = "top" start = [] }
  ]
  monitors.DP-2 = {
    position = "bottom"
    height = 30
    start = []
  }
}
```

See [here](/configuration/top-level-options#monitors-multiple) for the relevant config documentation.

## 3. Write your bar config(s)

Once you have the basic config structure set up, it's time to actually configure your bar(s).

The following pages in this section, as well as the modules section, 
provide detailed information on each configuration option.

Every module is an object with a `type` key which must be set.

Check [here](https://github.com/JakeStanger/ironbar/tree/master/examples) for example config files in each format.