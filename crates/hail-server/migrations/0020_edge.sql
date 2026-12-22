create schema edge;

create table edge.edge_line (
    id uuid primary key,
    org_id uuid not null references organisation (id),
    account_id uuid not null,
    device_id uuid not null,
    line_user text not null unique check (line_user ~ '^[a-z0-9._-]{1,64}$'),
    domain text not null check (domain ~ '^[A-Za-z0-9.-]{1,64}$' or domain ~ '^\[[0-9A-Fa-f:.]{2,45}\]$'),
    secret_ref text not null check (secret_ref ~ '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'),
    ha1 text not null check (ha1 ~ '^[0-9a-f]{32}$'),
    created_at timestamptz not null default now(),
    unique (org_id, id),
    unique (org_id, account_id, device_id),
    foreign key (org_id, account_id) references sip_account (org_id, id) on delete cascade,
    foreign key (org_id, device_id) references device (org_id, id) on delete cascade
);

create index edge_line_account_idx on edge.edge_line ((account_id::varchar));
create index edge_line_device_idx on edge.edge_line (org_id, device_id);

create table edge.edge_upstream (
    org_id uuid not null references organisation (id),
    account_id uuid not null,
    username text not null check (username ~ '^[A-Za-z0-9._~+%=!*-]{1,64}$'),
    auth_username text not null check (auth_username ~ '^[^"\\[:cntrl:]]{1,128}$'),
    domain text not null check (domain ~ '^[A-Za-z0-9.-]{1,64}$' or domain ~ '^\[[0-9A-Fa-f:.]{2,45}\]$'),
    realm text not null check (realm ~ '^[A-Za-z0-9._~+:-]{1,64}$'),
    host text not null check (host ~ '^[A-Za-z0-9.-]{1,253}$' or host ~ '^\[[0-9A-Fa-f:.]{2,45}\]$'),
    port integer check (port between 1 and 65535),
    transport text not null check (transport in ('udp')),
    auth_ha1 text not null check (auth_ha1 ~ '^[0-9a-f]{32}$'),
    expires integer not null default 600 check (expires between 60 and 3600),
    state text not null default 'active' check (state in ('active', 'disabled')),
    contact_addr text check (length(contact_addr) <= 253 and contact_addr ~ '^(([A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?\.)*[A-Za-z]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?|((25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])\.){3}(25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])|\[[0-9A-Fa-f]{0,4}(:[0-9A-Fa-f]{0,4}){2,7}\]|\[[0-9A-Fa-f]{0,4}(:[0-9A-Fa-f]{0,4}){1,5}:((25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])\.){3}(25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])\])(:(6553[0-5]|655[0-2][0-9]|65[0-4][0-9]{2}|6[0-4][0-9]{3}|[1-5][0-9]{4}|[1-9][0-9]{0,3}))?(;transport=udp)?$'),
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    primary key (org_id, account_id),
    unique (account_id),
    foreign key (org_id, account_id) references sip_account (org_id, id) on delete cascade
);

create index edge_upstream_uuid_idx on edge.edge_upstream ((account_id::varchar));

create table edge.version (
    table_name text primary key,
    table_version integer not null
);

insert into edge.version (table_name, table_version) values ('edge.subscriber', 7), ('edge.uacreg', 5);

create view edge.subscriber as
    select l.line_user::varchar as username,
           l.domain::varchar as domain,
           l.ha1::varchar as ha1,
           md5('ha1b:' || l.ha1)::varchar as ha1b
    from edge.edge_line l
    join device d on d.org_id = l.org_id and d.id = l.device_id
    join app_user p on p.org_id = d.org_id and p.id = d.user_id
    join sip_account a on a.org_id = l.org_id and a.id = l.account_id
    join edge.edge_upstream u on u.org_id = l.org_id and u.account_id = l.account_id
    where d.status = 'active'
      and p.status = 'active'
      and a.credential_mode = 'edge'
      and u.state = 'active'
      and exists (
          select 1 from assignment s
          where s.org_id = l.org_id
            and s.account_id = l.account_id
            and (s.user_id = d.user_id
                 or s.group_id in (select m.group_id from group_member m
                                   where m.org_id = l.org_id and m.user_id = d.user_id)));

create view edge.line as
    select l.account_id::varchar as account_uuid,
           l.line_user::varchar as line_user,
           l.domain::varchar as domain
    from edge.edge_line l
    join device d on d.org_id = l.org_id and d.id = l.device_id
    join app_user p on p.org_id = d.org_id and p.id = d.user_id
    join sip_account a on a.org_id = l.org_id and a.id = l.account_id
    join edge.edge_upstream u on u.org_id = l.org_id and u.account_id = l.account_id
    where d.status = 'active'
      and p.status = 'active'
      and a.credential_mode = 'edge'
      and u.state = 'active'
      and exists (
          select 1 from assignment s
          where s.org_id = l.org_id
            and s.account_id = l.account_id
            and (s.user_id = d.user_id
                 or s.group_id in (select m.group_id from group_member m
                                   where m.org_id = l.org_id and m.user_id = d.user_id)));

create view edge.uacreg as
    select u.account_id::varchar as l_uuid,
           u.account_id::varchar as l_username,
           u.domain::varchar as l_domain,
           u.username::varchar as r_username,
           u.domain::varchar as r_domain,
           u.realm::varchar as realm,
           u.auth_username::varchar as auth_username,
           ''::varchar as auth_password,
           u.auth_ha1::varchar as auth_ha1,
           ('sip:' || u.host || coalesce(':' || u.port, '') || ';transport=' || u.transport)::varchar as auth_proxy,
           u.expires,
           case when u.state = 'active' and a.credential_mode = 'edge' then 0 else 1 end as flags,
           0 as reg_delay,
           coalesce(u.contact_addr, '')::varchar as contact_addr,
           ''::varchar as socket
    from edge.edge_upstream u
    join sip_account a on a.org_id = u.org_id and a.id = u.account_id;
