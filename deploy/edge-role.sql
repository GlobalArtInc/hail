\set ON_ERROR_STOP on

select 'edge.subscriber'::regclass, 'edge.uacreg'::regclass, 'edge.line'::regclass, 'edge.version'::regclass;

select 'create role hail_edge login noinherit nosuperuser nocreatedb nocreaterole noreplication nobypassrls connection limit 40'
where not exists (select 1 from pg_roles where rolname = 'hail_edge') \gexec

alter role hail_edge login noinherit nosuperuser nocreatedb nocreaterole noreplication nobypassrls connection limit 40;
alter role hail_edge set search_path = edge;

select format('grant connect on database %I to hail_edge', current_database()) \gexec

revoke all on all tables in schema edge from hail_edge;
grant usage on schema edge to hail_edge;
grant select on edge.subscriber, edge.uacreg, edge.line, edge.version to hail_edge;
