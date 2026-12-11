# Disk layout for big-vps's OS disk. Addressed by-id — the two identical
# TOSHIBA 1.8T drives swap sda/sdb letters between boots.
# The SECOND disk (LABEL=persist) is declared in configuration.nix only;
# disko must never touch it — it holds the rescue-era nix store + dsa clone.
{
  disko.devices.disk.os = {
    device = "/dev/disk/by-id/ata-TOSHIBA_MG04ACA200EY_28I7K0JGF7QB";
    type = "disk";
    content = {
      type = "gpt";
      partitions = {
        # BIOS-legacy boot (i7-7700, no EFI) — GRUB embeds here on GPT.
        biosboot = {
          size = "1M";
          type = "EF02";
        };
        root = {
          size = "100%";
          content = {
            type = "filesystem";
            format = "ext4";
            mountpoint = "/";
          };
        };
      };
    };
  };
}
