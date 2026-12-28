CREATE TABLE factory_orders (
    id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id <= 2147483647),
    approval TEXT NOT NULL,
    phase TEXT NOT NULL,
    session_id TEXT,
    error TEXT,
    receipt TEXT
);
