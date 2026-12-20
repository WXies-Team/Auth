-- Apply on a new or upgraded Auth database before the coordinated cutover.
-- Safe to rerun: missing device-source columns from an earlier pre-release 001 are added below.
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
  KEY ix_expiry(expires_at)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
-- Earlier pre-release 001 databases already have oauth_requests without these columns.
-- MySQL 8 lacks ADD COLUMN IF NOT EXISTS, so probe information_schema and prepare ALTER only when needed.
SET @auth_has_ip = (
  SELECT COUNT(*) FROM information_schema.COLUMNS
  WHERE TABLE_SCHEMA=DATABASE() AND TABLE_NAME='oauth_requests' AND COLUMN_NAME='ip'
);
SET @auth_sql = IF(@auth_has_ip=0,
  'ALTER TABLE oauth_requests ADD COLUMN ip VARCHAR(64) NOT NULL DEFAULT '''' AFTER code_hash',
  'DO 0');
PREPARE auth_stmt FROM @auth_sql;
EXECUTE auth_stmt;
DEALLOCATE PREPARE auth_stmt;
SET @auth_has_ua = (
  SELECT COUNT(*) FROM information_schema.COLUMNS
  WHERE TABLE_SCHEMA=DATABASE() AND TABLE_NAME='oauth_requests' AND COLUMN_NAME='user_agent'
);
SET @auth_sql = IF(@auth_has_ua=0,
  'ALTER TABLE oauth_requests ADD COLUMN user_agent VARCHAR(512) NOT NULL DEFAULT '''' AFTER ip',
  'DO 0');
PREPARE auth_stmt FROM @auth_sql;
EXECUTE auth_stmt;
DEALLOCATE PREPARE auth_stmt;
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
