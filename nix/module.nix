# NixOS service for the pastry server, with Caddy in front for TLS.
self:
{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.services.pastry;

  # A path on the server, so that a secret is never copied into the store.
  secretPath = lib.types.pathWith {
    inStore = false;
    absolute = true;
  };

  arguments = [
    "--listen"
    "127.0.0.1:${toString cfg.port}"
    "--data-dir"
    "/var/lib/pastry"
    "--master-token-file"
    "%d/master-token"
    "--max-upload-bytes"
    (toString cfg.maxUploadBytes)
    "--backup-interval-seconds"
    (toString cfg.backupIntervalSeconds)
  ]
  ++ lib.optionals (cfg.s3.bucket != null) [
    "--s3-bucket"
    cfg.s3.bucket
    "--s3-endpoint"
    cfg.s3.endpoint
    "--s3-region"
    cfg.s3.region
    "--s3-prefix"
    cfg.s3.prefix
    "--s3-credentials-file"
    "%d/s3-credentials"
  ]
  ++ lib.optionals (cfg.ffmpeg != null) [
    "--ffmpeg"
    (lib.getExe' cfg.ffmpeg "ffmpeg")
  ];
in
{
  options.services.pastry = {
    enable = lib.mkEnableOption "the pastry paste server";

    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      description = "Package that provides `pastry-server`.";
    };

    domain = lib.mkOption {
      type = lib.types.str;
      example = "paste.landaire.net";
      description = "Host name that Caddy serves the site on.";
    };

    port = lib.mkOption {
      type = lib.types.port;
      default = 8080;
      description = "Local port the server listens on behind Caddy.";
    };

    masterTokenFile = lib.mkOption {
      type = secretPath;
      description = "File holding the master token, which unlocks a browser to upload and to approve devices. An agenix secret, for example.";
    };

    maxUploadBytes = lib.mkOption {
      type = lib.types.ints.positive;
      default = 1024 * 1024 * 1024;
      description = "Largest upload accepted, in bytes.";
    };

    backupIntervalSeconds = lib.mkOption {
      type = lib.types.ints.positive;
      default = 60;
      description = "Seconds between copies of the database to object storage, made only after changes.";
    };

    ffmpeg = lib.mkOption {
      type = lib.types.nullOr lib.types.package;
      default = pkgs.ffmpeg-headless;
      defaultText = lib.literalExpression "pkgs.ffmpeg-headless";
      description = "ffmpeg, which takes still frames of videos for link previews. Without it, a video's preview shows its name and size.";
    };

    s3 = {
      bucket = lib.mkOption {
        type = lib.types.nullOr lib.types.str;
        default = null;
        description = "Bucket for file contents and database copies. Without it they stay under /var/lib/pastry.";
      };

      endpoint = lib.mkOption {
        type = lib.types.str;
        example = "https://nbg1.your-objectstorage.com";
        description = "S3 endpoint URL.";
      };

      region = lib.mkOption {
        type = lib.types.str;
        example = "nbg1";
        description = "S3 region.";
      };

      prefix = lib.mkOption {
        type = lib.types.str;
        default = "pastry";
        description = "Key prefix for every object, so the bucket can hold other data.";
      };

      credentialsFile = lib.mkOption {
        type = secretPath;
        description = "File holding the access key ID on its first line and the secret access key on its second.";
      };
    };

    caddy.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Serve the site through Caddy with a certificate from Let's Encrypt.";
    };
  };

  config = lib.mkIf cfg.enable {
    systemd.services.pastry = {
      description = "pastry paste server";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [ "network-online.target" ];

      serviceConfig = {
        ExecStart = "${lib.getExe' cfg.package "pastry-server"} ${lib.escapeShellArgs arguments}";
        LoadCredential = [
          "master-token:${cfg.masterTokenFile}"
        ]
        ++ lib.optional (cfg.s3.bucket != null) "s3-credentials:${cfg.s3.credentialsFile}";
        Restart = "on-failure";
        # On SIGTERM the server finishes the requests in progress. A slow
        # upload or stream must not hold up a deploy for long.
        TimeoutStopSec = "15s";

        DynamicUser = true;
        StateDirectory = "pastry";
        StateDirectoryMode = "0700";
        UMask = "0077";

        CapabilityBoundingSet = "";
        LockPersonality = true;
        MemoryDenyWriteExecute = true;
        NoNewPrivileges = true;
        PrivateDevices = true;
        PrivateTmp = true;
        ProtectClock = true;
        ProtectControlGroups = true;
        ProtectHome = true;
        ProtectHostname = true;
        ProtectKernelLogs = true;
        ProtectKernelModules = true;
        ProtectKernelTunables = true;
        ProtectSystem = "strict";
        RestrictAddressFamilies = [
          "AF_INET"
          "AF_INET6"
        ];
        RestrictNamespaces = true;
        RestrictRealtime = true;
        SystemCallArchitectures = "native";
        SystemCallFilter = [ "@system-service" ];
      };
    };

    services.caddy = lib.mkIf cfg.caddy.enable {
      enable = true;
      # A private paste's path is its secret, so requests are not logged.
      virtualHosts.${cfg.domain} = {
        logFormat = "output discard";
        extraConfig = ''
          # Raw files are sent as stored, so range requests on them stay exact.
          @compressible not path /raw/*
          encode @compressible zstd gzip

          reverse_proxy 127.0.0.1:${toString cfg.port} {
            # While a deploy restarts the server, nothing listens for a
            # moment. Connecting is retried, so visitors wait instead of
            # getting an error. A failed connection sent nothing, so a retry
            # is safe for uploads too.
            lb_try_duration 30s
            lb_try_interval 100ms
          }
        '';
      };
    };

    networking.firewall.allowedTCPPorts = lib.mkIf cfg.caddy.enable [
      80
      443
    ];
  };
}
