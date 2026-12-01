-- intf: maintenance. A machine in maintenance raises no alerts; an end time ends it by
-- itself. "Isolated" machines keep only their link to the hub while in maintenance.
ALTER TABLE machines ADD COLUMN maintenance_since INTEGER;
ALTER TABLE machines ADD COLUMN maintenance_until INTEGER;
ALTER TABLE machines ADD COLUMN maintenance_note TEXT CHECK (LENGTH(maintenance_note) <= 200);
ALTER TABLE machines ADD COLUMN isolated INTEGER NOT NULL DEFAULT 0 CHECK (isolated IN (0, 1));
