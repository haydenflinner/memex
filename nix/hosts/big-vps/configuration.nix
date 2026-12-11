# big-vps — Hetzner auction box, HEL1-DC2 (95.216.35.54)
# i7-7700, 62G RAM, 2x TOSHIBA MG04ACA200EY 1.8T (BIOS-legacy boot).
# Disk 1 (by-id below): NixOS root. Disk 2 (LABEL=persist): reserve store,
# mounted read-write for the devnet's nix store + repo artifacts.
{ config, pkgs, lib, ... }:

let
  devnetScript = pkgs.writeShellScript "literate-devnet" ''
    set -e
    cd /persist/dsa
    exec ${pkgs.nix}/bin/nix develop --command sh -c 'cd host/web && exec npm run dev -- --host'
  '';
in
{
  networking.hostName = "big-vps";
  time.timeZone = "UTC";

  # disko's module contributes the mirroredBoots device from the declared
  # disk layout; setting devices here too trips the no-duplicates assertion.
  boot.loader.grub.enable = true;
  # Serial console for OOB recovery; Hetzner dedicated boxes expose ttyS0.
  boot.kernelParams = [ "console=tty0" "console=ttyS0,115200n8" ];

  # The reserve disk — survives reinstalls, holds the shared nix store seed,
  # the dsa clone, tailscale state and future build caches.
  fileSystems."/persist" = {
    device = "/dev/disk/by-label/persist";
    fsType = "ext4";
    options = [ "nofail" ];
  };

  networking.useDHCP = true;
  networking.firewall = {
    enable = true;
    trustedInterfaces = [ "tailscale0" ];
    # devnet: vite serves the app, relay ports are allocated per-run
    allowedTCPPorts = [ 5199 ];
    allowedTCPPortRanges = [ { from = 30000; to = 45000; } ];
    allowedUDPPorts = [ 3478 ]; # stun
  };

  services.openssh = {
    enable = true;
    settings.PasswordAuthentication = false;
  };
  users.users.root.openssh.authorizedKeys.keys = [
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIPrduGHvzT4NiFszl0oPbBKP4PYYL0J6x/Nc1Fqpf3Wb big-vps"
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIK1FB1lstJQjc/MLfRqpAEibSRnSxr7lIBP77JI97lTD nina-vps"
  ];

  services.tailscale.enable = true;

  # Canonical checkout path for tooling; the real clone lives on the reserve disk.
  systemd.tmpfiles.rules = [ "L+ /root/dsa - - - - /persist/dsa" ];

  nix.settings = {
    experimental-features = [ "nix-command" "flakes" ];
    # The devnet builds lean on this; substituters alone would rebuild the world.
    max-jobs = "auto";
    cores = 0;
    # Sign paths as they enter caches; nix-serve signs its narinfos with the same key.
    secret-key-files = "/persist/nixos-cache-key.sec";
    trusted-public-keys = [ "bigvps-cache-1:fw3kK01WPuuQgfApsXu6fnZEdactMY6qIgOS+UbZKbs=" ];
    # Every local build lands in a durable binary cache on the reserve disk.
    post-build-hook = pkgs.writeShellScript "bigvps-cache-push" ''
      exec ${pkgs.nix}/bin/nix copy --to file:///persist/cache $OUT_PATHS
    '';
  };

  # The box is itself a substituter for the tailnet: serves its local store at
  # http://100.68.241.44:5000 (eth0 :5000 stays closed — tailscale0 is trusted).
  # nix-serve-ng (not services.nix-serve — the Perl one needs Nix::Config
  # bindings that no longer ship); narinfos are signed via secret-key-files.
  systemd.services.nix-serve-ng = {
    description = "nix-serve-ng binary cache (tailnet substituter)";
    wantedBy = [ "multi-user.target" ];
    after = [ "network.target" "persist.mount" ];
    serviceConfig = {
      ExecStart = "${pkgs.nix-serve-ng}/bin/nix-serve --host 0.0.0.0 --port 5000";
      Restart = "on-failure";
      RestartSec = "10s";
    };
  };

  # /persist/cache (post-build-hook push target) as a plain static binary
  # cache on :5001. A fresh rescue/install substitutes straight from the
  # reserve disk — even artifacts no longer in the local store.
  systemd.services.persist-cache-serve = {
    description = "static binary cache for /persist/cache";
    wantedBy = [ "multi-user.target" ];
    after = [ "persist.mount" ];
    serviceConfig = {
      ExecStart = "${pkgs.python3}/bin/python3 -m http.server 5001 --bind 0.0.0.0 --directory /persist/cache";
      Restart = "on-failure";
      RestartSec = "10s";
    };
  };

  # Boot the devnet through the repo's own devShell — the flake stays the single
  # source of truth for the toolchain.
  systemd.services.literate-devnet = {
    description = "Nina devnet (vite + literate-keeper + iroh-relay)";
    wantedBy = [ "multi-user.target" ];
    after = [ "network-online.target" "tailscaled.service" "persist.mount" ];
    wants = [ "network-online.target" "tailscaled.service" ];
    path = [ pkgs.git pkgs.nodejs_26 pkgs.bash ];
    environment.LIT_DEV_PUBLIC = "100.68.241.44";
    environment.DSA_SCCACHE_DIR = "/persist/sccache";
    serviceConfig = {
      Type = "simple";
      ExecStart = devnetScript;
      Restart = "on-failure";
      RestartSec = "10s";
      KillMode = "control-group";
    };
  };

  # Interactive shells get the same persistent sccache dir the devnet
  # unit gets, so every agent on the box shares one cache.
  environment.sessionVariables.DSA_SCCACHE_DIR = "/persist/sccache";

  environment.systemPackages = with pkgs; [
    git
    rsync
    curl
    htop
    tmux
    fd
    ripgrep
  ];

  system.stateVersion = "25.11";
}
