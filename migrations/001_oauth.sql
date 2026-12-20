-- Apply once on a new or upgraded Auth database before the coordinated cutover.
-- Existing identities, credentials, application registrations and consents stay intact.
CREATE TABLE IF NOT EXISTS session_proofs (
  sid BIGINT PRIMARY KEY, verified_mfa TINYINT NOT NULL, parent_sid BIGINT NULL,
  passkey_id BIGINT NULL,
  KEY ix_parent(parent_sid)
) ENGINE=InnoDB;
CREATE TABLE IF NOT EXISTS oauth_requests (
  tx_hash BINARY(64) PRIMARY KEY,
  client_id VARBINARY(64) NOT NULL, redirect_uri TEXT NOT NULL,
  state TEXT NOT NULL, nonce VARCHAR(512) NOT NULL, challenge CHAR(43) NOT NULL,
  scope VARCHAR(255) NOT NULL, expires_at BIGINT NOT NULL,
  uid BIGINT NULL, web_sid BIGINT NULL, code_hash BINARY(64) UNIQUE,
  ip VARCHAR(64) NOT NULL DEFAULT '', user_agent VARCHAR(512) NOT NULL DEFAULT '',
  KEY ix_expiry(expires_at)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
CREATE TABLE IF NOT EXISTS oauth_grants (
  sid BIGINT PRIMARY KEY, client_id VARBINARY(64) NOT NULL,
  scope VARCHAR(255) NOT NULL, nonce VARCHAR(512) NOT NULL,
  user_version INT NOT NULL, auth_time BIGINT NOT NULL, verified_mfa TINYINT NOT NULL
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
CREATE TABLE IF NOT EXISTS oauth_refresh (
  token_hash BINARY(64) PRIMARY KEY, sid BIGINT NOT NULL,
  expires_at BIGINT NOT NULL, used_at BIGINT NULL,
  KEY ix_sid(sid), KEY ix_expiry(expires_at)
) ENGINE=InnoDB;
