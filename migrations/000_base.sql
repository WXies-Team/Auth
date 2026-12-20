-- 仅用于空库。基线为 Go EnsureSchema 2026-11-26-w12；时间戳为毫秒。

CREATE TABLE users (
    id            BIGINT       NOT NULL,
    email         VARCHAR(255) NOT NULL,
    password_hash VARCHAR(255) NULL,
    created_at    BIGINT       NOT NULL,
    token_version INT          NOT NULL DEFAULT 1,
    role VARCHAR(16) NOT NULL DEFAULT 'user',
    pending_delete_at BIGINT NOT NULL DEFAULT 0,
    password_must_change TINYINT NOT NULL DEFAULT 0,
    login_notify TINYINT NOT NULL DEFAULT 1,
    PRIMARY KEY (id),
    UNIQUE KEY uq_users_email (email)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE otp_codes (
    id           INT          NOT NULL AUTO_INCREMENT,
    email        VARCHAR(255) NOT NULL,
    purpose      VARCHAR(16)  NOT NULL,
    code_hash    CHAR(64)     NOT NULL,
    expires_at   BIGINT       NOT NULL,
    attempts     INT          NOT NULL DEFAULT 0,
    used         TINYINT      NOT NULL DEFAULT 0,
    created_at   BIGINT       NOT NULL,
    last_sent_at BIGINT       NOT NULL,
    uid          BIGINT       NOT NULL DEFAULT 0,
    PRIMARY KEY (id),
    KEY idx_otp_active (email, purpose, used, created_at),
    KEY idx_otp_day (email, created_at),
    KEY idx_otp_uid (uid, purpose),
    KEY idx_otp_code_hash (code_hash)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE app_config (
    `key`  VARCHAR(64) NOT NULL,
    value  TEXT        NOT NULL,
    PRIMARY KEY (`key`)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE sessions (
    id           BIGINT       NOT NULL,
    user_id      BIGINT       NOT NULL,
    app          VARCHAR(32)  NOT NULL,
    device       VARCHAR(191) NOT NULL,
    ip           VARCHAR(45)  NOT NULL,
    user_agent   VARCHAR(512) NOT NULL,
    created_at   BIGINT       NOT NULL,
    last_seen_at BIGINT       NOT NULL,
    revoked_at   BIGINT       NULL,
    absolute_expires_at BIGINT NOT NULL DEFAULT 0,
    family_id           BIGINT NOT NULL DEFAULT 0,
    rotated_at          BIGINT NOT NULL DEFAULT 0,
    prev_token_hash     CHAR(64) NULL,
    prev_csrf_hash      CHAR(64) NULL,
    prev_valid_until    BIGINT NOT NULL DEFAULT 0,
    impersonator_uid    BIGINT NOT NULL DEFAULT 0,
    web_token_hash CHAR(64) NULL,
    web_csrf_hash CHAR(64) NULL,
    reauth_at BIGINT NULL,
    PRIMARY KEY (id),
    UNIQUE KEY uq_sessions_prev_token (prev_token_hash),
    KEY idx_sessions_user (user_id, revoked_at),
    KEY idx_sessions_abs (absolute_expires_at),
    UNIQUE KEY uq_sessions_web_token (web_token_hash)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE user_profile (
    user_id      BIGINT       NOT NULL,
    nickname     VARCHAR(64)  NOT NULL DEFAULT '',
    avatar_color INT          NOT NULL DEFAULT 0,
    avatar_image MEDIUMTEXT   NULL,
    updated_at   BIGINT       NOT NULL,
    PRIMARY KEY (user_id)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE admin_scopes (
    uid        BIGINT      NOT NULL,
    app        VARCHAR(32) NOT NULL,
    granted_by BIGINT      NOT NULL,
    granted_at BIGINT      NOT NULL,
    PRIMARY KEY (uid, app)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE user_bans (
  uid BIGINT NOT NULL, app VARCHAR(64) NOT NULL DEFAULT '*',
  until_ms BIGINT NOT NULL DEFAULT 0, reason VARCHAR(255) NOT NULL DEFAULT '',
  banned_by BIGINT NOT NULL DEFAULT 0, created_at BIGINT NOT NULL,
  PRIMARY KEY (uid, app)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE project_policy (
  app VARCHAR(64) NOT NULL PRIMARY KEY, restricted TINYINT NOT NULL DEFAULT 0,
  mfa_required TINYINT NOT NULL DEFAULT 0,
  allowed_domains VARCHAR(1024) NOT NULL DEFAULT '',
  session_days INT NOT NULL DEFAULT 0,
  enforce_legacy_upgrade TINYINT NOT NULL DEFAULT 0,
  updated_by BIGINT NOT NULL DEFAULT 0, updated_at BIGINT NOT NULL DEFAULT 0
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE project_access (
  app VARCHAR(64) NOT NULL, uid BIGINT NOT NULL, granted_by BIGINT NOT NULL DEFAULT 0,
  created_at BIGINT NOT NULL DEFAULT 0, PRIMARY KEY (app, uid)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE audit_logs (
    id          BIGINT       NOT NULL,
    ts          BIGINT       NOT NULL,
    actor_uid   BIGINT       NULL,
    actor_email VARCHAR(255) NOT NULL DEFAULT '',
    action      VARCHAR(64)  NOT NULL,
    result      VARCHAR(8)   NOT NULL,
    target_uid  BIGINT       NULL,
    ip          VARCHAR(45)  NOT NULL DEFAULT '',
    user_agent  VARCHAR(512) NOT NULL DEFAULT '',
    detail      TEXT         NULL,
    PRIMARY KEY (id),
    KEY idx_audit_actor (actor_uid, ts),
    KEY idx_audit_target (target_uid, ts),
    KEY idx_audit_action (action, ts),
    KEY idx_audit_ts (ts, id)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE passkeys (
    id               BIGINT       NOT NULL,
    user_id          BIGINT       NOT NULL,
    name             VARCHAR(64)  NOT NULL,
    credential_id    VARCHAR(512) NOT NULL,
    rp_id            VARCHAR(64)  NOT NULL,
    public_key       VARBINARY(1024) NOT NULL,
    sign_count       BIGINT       NOT NULL DEFAULT 0,
    transports       VARCHAR(64)  NOT NULL DEFAULT '',
    aaguid           CHAR(32)     NOT NULL DEFAULT '',
    backup_eligible  TINYINT      NOT NULL DEFAULT 0,
    backup_state     TINYINT      NOT NULL DEFAULT 0,
    created_at       BIGINT       NOT NULL,
    last_used_at     BIGINT       NULL,
    PRIMARY KEY (id),
    UNIQUE KEY uq_passkeys_cred (credential_id),
    KEY idx_passkeys_user (user_id)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE totp_factors (
    user_id            BIGINT      NOT NULL,
    secret_cipher      VARBINARY(256) NOT NULL,
    enabled            TINYINT     NOT NULL DEFAULT 0,
    last_used_timestep BIGINT      NOT NULL DEFAULT 0,
    created_at         BIGINT      NOT NULL,
    confirmed_at       BIGINT      NULL,
    PRIMARY KEY (user_id)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE recovery_codes (
    id         INT          NOT NULL AUTO_INCREMENT,
    user_id    BIGINT       NOT NULL,
    code_hash  CHAR(64)     NOT NULL,
    used       TINYINT      NOT NULL DEFAULT 0,
    used_at    BIGINT       NULL,
    created_at BIGINT       NOT NULL,
    PRIMARY KEY (id),
    KEY idx_recovery_user (user_id, used)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE webauthn_challenges (
    id           BIGINT      NOT NULL,
    kind         VARCHAR(16) NOT NULL,
    user_id      BIGINT      NULL,
    session_data TEXT        NOT NULL,
    expires_at   BIGINT      NOT NULL,
    created_at   BIGINT      NOT NULL,
    PRIMARY KEY (id),
    KEY idx_chal_exp (expires_at)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE login_states (
    token_hash CHAR(64)    NOT NULL,
    user_id    BIGINT      NOT NULL,
    method     VARCHAR(16) NOT NULL,
    attempts   INT         NOT NULL DEFAULT 0,
    expires_at BIGINT      NOT NULL,
    created_at BIGINT      NOT NULL,
    app VARCHAR(32) NOT NULL DEFAULT 'web',
    PRIMARY KEY (token_hash),
    KEY idx_ls_user (user_id)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE ai_usage (
    scope   VARCHAR(8)  NOT NULL,
    subject VARCHAR(32) NOT NULL,
    day     VARCHAR(10) NOT NULL,
    count   INT         NOT NULL,
    prompt_tokens INT NOT NULL DEFAULT 0,
    completion_tokens INT NOT NULL DEFAULT 0,
    PRIMARY KEY (scope, subject, day)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE user_invites (
  id BIGINT PRIMARY KEY,
  email VARCHAR(255) NOT NULL,
  app VARCHAR(64) NOT NULL DEFAULT '',
  invited_by BIGINT NOT NULL DEFAULT 0,
  token_hash VARCHAR(64) NOT NULL,
  created_at BIGINT NOT NULL,
  expires_at BIGINT NOT NULL,
  accepted_at BIGINT NOT NULL DEFAULT 0,
  revoked_at BIGINT NOT NULL DEFAULT 0,
  UNIQUE KEY uq_invites_token (token_hash),
  KEY idx_invites_email (email, accepted_at, revoked_at, expires_at)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE oauth_clients (
  app VARCHAR(64) NOT NULL PRIMARY KEY,
  client_id VARCHAR(64) NOT NULL UNIQUE,
  secret_hash VARCHAR(128) NOT NULL DEFAULT '',
  redirect_uris TEXT NOT NULL,
  created_by BIGINT NOT NULL DEFAULT 0,
  created_at BIGINT NOT NULL DEFAULT 0
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE oauth_consents (
  app VARCHAR(64) NOT NULL,
  uid BIGINT NOT NULL,
  scopes VARCHAR(255) NOT NULL DEFAULT '',
  created_at BIGINT NOT NULL,
  last_used_at BIGINT NOT NULL,
  PRIMARY KEY (app, uid),
  KEY idx_oauth_consents_uid (uid, last_used_at)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE trusted_devices (
  id BIGINT NOT NULL,
  uid BIGINT NOT NULL,
  token_hash CHAR(64) NOT NULL,
  ua_hash CHAR(64) NOT NULL,
  label VARCHAR(128) NOT NULL DEFAULT '',
  created_at BIGINT NOT NULL,
  expires_at BIGINT NOT NULL,
  last_used_at BIGINT NOT NULL,
  PRIMARY KEY (id),
  UNIQUE KEY uq_trusted_token (token_hash),
  KEY idx_trusted_uid (uid, expires_at)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE login_ips (
  uid BIGINT NOT NULL,
  ip VARCHAR(45) NOT NULL,
  first_seen_at BIGINT NOT NULL,
  last_seen_at BIGINT NOT NULL,
  PRIMARY KEY (uid, ip),
  KEY idx_login_ips_last (uid, last_seen_at)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE search_cache (
    query_hash    VARCHAR(64) PRIMARY KEY,
    query_norm    TEXT NOT NULL,
    provider      VARCHAR(32) NOT NULL,
    response_json MEDIUMTEXT NOT NULL,
    created_at    BIGINT NOT NULL,
    expires_at    BIGINT NOT NULL,
    hit_count     INT NOT NULL DEFAULT 0,
    KEY idx_search_cache_expires (expires_at)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;

CREATE TABLE search_usage (
    scope   VARCHAR(8)  NOT NULL,
    subject VARCHAR(32) NOT NULL,
    day     VARCHAR(10) NOT NULL,
    count   INT         NOT NULL,
    PRIMARY KEY (scope, subject, day)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_general_ci;
