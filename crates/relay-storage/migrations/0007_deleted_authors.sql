-- An older app rejects this newer schema and leaves the database in place.
CREATE TABLE deleted_authors (conversation_id TEXT NOT NULL, actor_id TEXT NOT NULL, PRIMARY KEY (conversation_id, actor_id));
