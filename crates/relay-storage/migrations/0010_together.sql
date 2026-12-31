-- Times are unix seconds up to the year 9999, which also refuses milliseconds. NULs are
-- refused first, because length() and GLOB stop at one and would miss what follows.
CREATE TABLE puzzle_games (
    puzzle_id TEXT NOT NULL PRIMARY KEY CHECK (
        instr(CAST(puzzle_id AS BLOB), X'00') = 0 AND length(puzzle_id) <= 12 AND (
            puzzle_id GLOB 'd-[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'
            OR (puzzle_id GLOB 'p-[1-9]*-[678]' AND substr(puzzle_id, 3, length(puzzle_id) - 4) NOT GLOB '*[^0-9]*')
        )
    ),
    cells TEXT NOT NULL CHECK (instr(CAST(cells AS BLOB), X'00') = 0 AND length(cells) IN (36, 49, 64) AND cells NOT GLOB '*[^.xf]*'),
    active_ms INTEGER NOT NULL CHECK (active_ms >= 0),
    hints INTEGER NOT NULL CHECK (hints BETWEEN 0 AND 255),
    solved_at INTEGER CHECK (solved_at BETWEEN 0 AND 253402300799),
    updated_at INTEGER NOT NULL CHECK (updated_at BETWEEN 0 AND 253402300799)
) STRICT;
CREATE TABLE reminders (
    id TEXT NOT NULL PRIMARY KEY CHECK (
        instr(CAST(id AS BLOB), X'00') = 0 AND length(id) = 10 AND id NOT GLOB '*[^23456789abcdefghjkmnpqrstuvwxyz]*'
    ),
    text TEXT NOT NULL CHECK (instr(CAST(text AS BLOB), X'00') = 0 AND length(text) BETWEEN 1 AND 200 AND length(CAST(text AS BLOB)) <= 800),
    due_at INTEGER NOT NULL CHECK (due_at BETWEEN 0 AND 253402300799),
    offset_minutes INTEGER NOT NULL CHECK (offset_minutes BETWEEN -1080 AND 1080),
    conversation_id TEXT,
    shared INTEGER NOT NULL CHECK (shared = 0 OR (shared = 1 AND conversation_id IS NOT NULL)),
    done_at INTEGER CHECK (done_at BETWEEN 0 AND 253402300799),
    created_at INTEGER NOT NULL CHECK (created_at BETWEEN 0 AND 253402300799)
) STRICT;
