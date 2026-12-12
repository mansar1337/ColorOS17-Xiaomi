# DSU toggle module

KernelSU module: DSU image as the default boot target, with a
one-tap switch between the ColorOS 17 DSU system and stock.

- Install in either system (stock HyperOS or the DSU image).
- While in DSU, `service.sh` re-arms `gsi_tool enable` on every
  boot (the flag is consumed by the boot that uses it), unless
  the opt-out flag `/data/adb/dsu-no-autoboot` exists. The ROM
  tree also carries the same re-arm as an init service
  (`odm/etc/init/dsu-autoboot.rc`), so this module is only
  needed for the toggle action (and on images built before it).
- The module **Action** button toggles and reboots:
  in DSU — opt out + `gsi_tool disable` + reboot to stock;
  in stock — clear opt-out + `gsi_tool enable` + reboot to DSU.
- In stock, `service.sh` deliberately does nothing (no auto
  reboot loops if the DSU image fails to boot).

Build: zip the contents of this directory (module.prop at the
zip root) and install via KernelSU Manager / `ksud module install`.
