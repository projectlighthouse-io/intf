-- intf: the address range a team's pools are carved from (each pool gets one slice,
-- e.g. 10.80.1.0/24). A default, so the toolkit's own team inserts keep working.
alter table teams add column mesh_range text not null default '10.80.0.0/16';
