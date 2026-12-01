Ironbar can be installed from source or using your preferred package manager.
An incomplete list of installation methods are listed below.

It is also recommended to install a [Nerd Font](https://www.nerdfonts.com/#home) for displaying symbols.

![Packaging status](https://repology.org/badge/vertical-allrepos/ironbar.svg)

### Cargo

[crate](https://crates.io/crates/ironbar)

#### Using cargo-binstall

Ensure you have [cargo-binstall](https://github.com/cargo-bins/cargo-binstall) and the [runtime depedencies](/guides/compiling#build-requirements) installed. 
This installs the prebuilt binary from the latest GitHub release.

```sh
cargo binstall ironbar --locked
```

#### From source

Ensure you have the [build dependencies](/guides/compiling#build-requirements) installed.

```sh
cargo install ironbar --locked
```

### Arch Linux

[official package](https://archlinux.org/packages/extra/x86_64/ironbar) | [aur git package](https://aur.archlinux.org/packages/ironbar-git)

```sh
pacman -S ironbar
# or
yay -S ironbar-git
```

### Nix

[nix package](https://search.nixos.org/packages?channel=unstable&show=ironbar)

```sh
nix-shell -p ironbar
```

#### Flake

A derivation & flake is included with this repo.

<details>
<summary>Example usage</summary>

```nix
{
  # Add the ironbar flake input
  inputs.nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
  inputs.ironbar = {
    url = "github:JakeStanger/ironbar";
    inputs.nixpkgs.follows = "nixpkgs";
  };
  inputs.hm = {
    url = "github:nix-community/home-manager";
    inputs.nixpkgs.follows = "nixpkgs";
  };

  outputs = inputs: {
    homeManagerConfigurations."USER@HOSTNAME" = inputs.hm.lib.homeManagerConfiguration {
      pkgs = nixpkgs.legacyPackages.x86_64-linux;
      modules = [
        # And add the home-manager module
        inputs.ironbar.homeManagerModules.default
        {
          # And configure
          programs.ironbar = {
            enable = true;
            systemd = true;
            config = {
              # An example: 
              monitors = {
                DP-1 = {
                  anchor_to_edges = true;
                  position = "top";
                  height = 16;
                  start = [
                    { type = "clock"; }
                  ];
                  end = [
                    { 
                      type = "tray";
                      icon_size = 16;
                    }
                  ];
                };
              };
            };
            style = /* css */ ''
              /* An example */
              * {
                font-family: Noto Sans Nerd Font, sans-serif;
                font-size: 16px;
                border: none;
                border-radius: 0;
              }
            '';
            package = inputs.ironbar;
            features = ["feature" "another_feature"];
          };
        }
      ];
    };
  };
}
```

</details>

CI builds are automatically cached to Cachix.

- Subsituter: `jakestanger.cachix.org`
- Public key: `jakestanger.cachix.org-1:VWJE7AWNe5/KOEvCQRxoE8UsI2Xs2nHULJ7TEjYm7mM=`

### Void Linux

[void package](https://github.com/void-linux/void-packages/tree/master/srcpkgs/ironbar)

```sh
xbps-install ironbar
```

### Source

[repo](https://github.com/jakestanger/ironbar)

Ironbar can be built from source to use the latest in-development version.
See [here](/guides/compiling) for information.

## Running

> [!IMPORTANT]
> Versions before `0.20.0` shipped with a single `ironbar` binary only.
> Newer versions ship two binaries: `ironbar` and `ironbard`.

Once installed, ironbar can be launched using the `ironbar` binary.
This automatically spawns and handles the `ironbard` instance,
and also acts as the CLI interface for interacting with a running bar over [IPC](/dynamic-content/ipc).

```sh
$ ironbar
2026-11-28T16:27:12.355351Z  INFO ironbard: 173: Ironbar version 0.20.0-pre-514e8c0
2026-11-28T16:27:12.355366Z  INFO ironbard: 178: Starting application
2026-11-28T16:27:12.424152Z  INFO ironbard::ipc: 64: Starting IPC on /run/user/1000/ironbar-ipc.sock
2026-11-28T16:27:12.426249Z  INFO ironbard::bar: 131: Initializing bar 'DP-1' on 'DP-1'
```

For detailed CLI usage, run `ironbar --help`.

### Logging

The log level can be controlled using two separate environment variables:

- `IRONBAR_LOG` - Controls the master log level, and logging to `stderr`. This defaults to `info`.
- `IRONBAR_FILE_LOG` - Controls the log level written to `~/.local/share/ironbar/*.log`. This defaults to `warn`.

> [!TIP]
> Logging can be controlled per rust module.
> For example, to capture debug logs for the clock module only, you could set `IRONBAR_LOG=info,ironbard::modules::clock=debug`.
> This also applies to dependency crates.

> [!NOTE]
> The log level for the file output *cannot* be more verbose than the master log level.
> e.g. you cannot set `trace` or `debug` in the file log if `IRONBAR_LOG` is set to `info`.