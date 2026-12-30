CREATE TABLE schema_info(
 id INTEGER PRIMARY KEY CHECK(id=1), checksum BLOB NOT NULL
) STRICT;

CREATE TABLE accounts(
 id TEXT PRIMARY KEY,
 subject TEXT NOT NULL CHECK(subject<>''),
 workspace TEXT NOT NULL CHECK(workspace<>''),
 email TEXT NOT NULL, nickname TEXT NOT NULL, remark TEXT NOT NULL DEFAULT '',
 plan TEXT NOT NULL, auth INTEGER NOT NULL DEFAULT 1 CHECK(auth BETWEEN 0 AND 4),
 created INTEGER NOT NULL DEFAULT (unixepoch()), last_used INTEGER, verified INTEGER, error TEXT,
 slot TEXT CHECK(slot IS NULL OR slot='default' OR slot=id),
 opened INTEGER,
 UNIQUE(subject,workspace),
 UNIQUE(slot)
) STRICT;
CREATE INDEX recent ON accounts(coalesce(opened,last_used) DESC,created DESC,id);

CREATE TABLE credential_entries(
 account_id TEXT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE, key_id TEXT UNIQUE NOT NULL
) STRICT;

CREATE TABLE operations(
 id TEXT PRIMARY KEY, kind TEXT NOT NULL, target TEXT, phase TEXT NOT NULL,
 revision INTEGER NOT NULL DEFAULT 0, result TEXT, updated INTEGER NOT NULL DEFAULT (unixepoch())
) STRICT;
CREATE UNIQUE INDEX active_op ON operations((1)) WHERE result IS NULL;
