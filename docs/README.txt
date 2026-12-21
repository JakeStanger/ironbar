This directory contains the documentation used to build the documentation site, hosted at https://ironb.ar.

The docs site is automatically built based on this structure, and will include all `.md` files present.
Navigation is built from the structure here; to control page order, use a `.order` file containing file names (excluding extension).

Documentation will be built and published for any code in master, and any `schema.json` changes.
New version tags will also trigger a build.
PRs will build a preview version of the site to verify changes.

Find info on writing docs here:
https://ironb.ar/guides/development-guide/#documentation

The documentation website code can be found at:
https://github.com/jakestanger/ironbar-docs