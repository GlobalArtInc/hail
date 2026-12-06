use std::fmt;

use sqlx::postgres::{PgArguments, PgRow};
use sqlx::{PgExecutor, Postgres, query::Query};
use uuid::Uuid;

use super::{OrgScope, StoreError, column};

pub const MAX_RANK: i32 = 100;
pub const SORT_KEY_CHARS: usize = 64;

#[derive(Clone, PartialEq, Eq)]
pub enum Matching {
    Everyone,
    Prefix(String),
    Fuzzy(String),
}

impl fmt::Debug for Matching {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Matching::Everyone => f.write_str("Everyone"),
            Matching::Prefix(text) => write!(f, "Prefix(<{} chars>)", text.chars().count()),
            Matching::Fuzzy(text) => write!(f, "Fuzzy(<{} chars>)", text.chars().count()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Position {
    pub rank: i32,
    pub sort_key: String,
    pub id: Uuid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Search {
    pub matching: Matching,
    pub after: Option<Position>,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub department: Option<String>,
    pub extensions: Vec<String>,
    pub position: Position,
}

impl Entry {
    fn from_row(row: &PgRow) -> Result<Entry, StoreError> {
        let id = column(row, "id")?;
        Ok(Entry {
            id,
            name: column(row, "name")?,
            email: column(row, "email")?,
            department: column(row, "department")?,
            extensions: column(row, "extensions")?,
            position: Position {
                rank: column(row, "rank")?,
                sort_key: column(row, "sort_key")?,
                id,
            },
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub entries: Vec<Entry>,
    pub next: Option<Position>,
}

fn escaped(text: &str) -> String {
    let mut pattern = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(character, '\\' | '%' | '_') {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern
}

fn word_prefix(text: &str) -> String {
    format!("% {}%", escaped(text))
}

fn prefix(text: &str) -> String {
    format!("{}%", escaped(text))
}

pub fn search_query(scope: &OrgScope, search: &Search) -> Query<'static, Postgres, PgArguments> {
    let (everyone, words, extensions, fuzzy) = match &search.matching {
        Matching::Everyone => (true, None, None, None),
        Matching::Prefix(text) => (false, Some(word_prefix(text)), Some(prefix(text)), None),
        Matching::Fuzzy(text) => (
            false,
            Some(word_prefix(text)),
            Some(prefix(text)),
            Some(text.clone()),
        ),
    };
    let after = search.after.as_ref();
    sqlx::query(
        "with hits (id, rank) as ( \
             select listed.id, 0 from app_user listed where listed.org_id = $1 and $9 \
             union all \
             select named.id, 0 from app_user named where named.org_id = $1 \
             and lower(' ' || coalesce(named.display_name, '') || ' ' || named.email || ' ' || coalesce(case when jsonb_typeof(named.attributes -> 'department') = 'string' then named.attributes ->> 'department' end, '')) \
             like lower($6) escape '\\' \
             union all \
             select assigned.user_id, 0 from assignment assigned \
             join sip_account account on account.org_id = assigned.org_id and account.id = assigned.account_id \
             where assigned.org_id = $1 and assigned.user_id is not null \
             and lower(substring(account.aor from '^[sS][iI][pP][sS]?:([^;:@]+)[^@]*@[^@]*$')) like lower($7) escape '\\' \
             union all \
             select fuzzy.id, 100 - (word_similarity(lower($8), lower(' ' || coalesce(fuzzy.display_name, '') || ' ' || fuzzy.email || ' ' || coalesce(case when jsonb_typeof(fuzzy.attributes -> 'department') = 'string' then fuzzy.attributes ->> 'department' end, ''))) * 100)::int \
             from app_user fuzzy where fuzzy.org_id = $1 \
             and lower($8) <% lower(' ' || coalesce(fuzzy.display_name, '') || ' ' || fuzzy.email || ' ' || coalesce(case when jsonb_typeof(fuzzy.attributes -> 'department') = 'string' then fuzzy.attributes ->> 'department' end, '')) \
         ), \
         best as (select id, min(rank) as rank from hits group by id), \
         page as ( \
             select u.id, best.rank, \
             left(lower(coalesce(nullif(btrim(u.display_name), ''), u.email)), 64) as sort_key, \
             coalesce(nullif(btrim(u.display_name), ''), u.email) as name, u.email, \
             nullif(btrim(case when jsonb_typeof(u.attributes -> 'department') = 'string' then u.attributes ->> 'department' end), '') as department \
             from best join app_user u on u.org_id = $1 and u.id = best.id \
             where u.status = 'active' \
             and ($3::int is null or (best.rank, left(lower(coalesce(nullif(btrim(u.display_name), ''), u.email)), 64), u.id) > ($3, $4, $5)) \
             order by best.rank, sort_key, u.id \
             limit $2 \
         ) \
         select page.id, page.rank, page.sort_key, page.name, page.email, page.department, \
         array( \
             select ext.extension from ( \
                 select substring(own_account.aor from '^[sS][iI][pP][sS]?:([^;:@]+)[^@]*@[^@]*$') as extension, min(own_line.position) as position \
                 from assignment own_line join sip_account own_account \
                 on own_account.org_id = own_line.org_id and own_account.id = own_line.account_id \
                 where own_line.org_id = $1 and own_line.user_id = page.id group by 1 \
             ) ext where ext.extension is not null order by ext.position, ext.extension \
         ) as extensions \
         from page order by page.rank, page.sort_key, page.id",
    )
    .bind(scope.org_id())
    .bind(i64::from(search.limit.max(1)) + 1)
    .bind(after.map(|position| position.rank))
    .bind(after.map(|position| position.sort_key.clone()))
    .bind(after.map(|position| position.id))
    .bind(words)
    .bind(extensions)
    .bind(fuzzy)
    .bind(everyone)
}

pub async fn search<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    search: &Search,
) -> Result<Page, StoreError> {
    let rows = search_query(scope, search).fetch_all(db).await?;
    let mut entries = rows
        .iter()
        .map(Entry::from_row)
        .collect::<Result<Vec<Entry>, StoreError>>()?;
    let limit = usize::try_from(search.limit.max(1)).unwrap_or(usize::MAX);
    if entries.len() <= limit {
        return Ok(Page {
            entries,
            next: None,
        });
    }
    entries.truncate(limit);
    let next = entries.last().map(|entry| entry.position.clone());
    Ok(Page { entries, next })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_metacharacters_are_escaped_and_nothing_else() {
        assert_eq!(escaped(r"50%_a\b"), r"50\%\_a\\b");
        assert_eq!(escaped("Ольга 2002"), "Ольга 2002");
        assert_eq!(word_prefix("a%"), r"% a\%%");
        assert_eq!(prefix("_"), r"\_%");
    }

    #[test]
    fn the_search_text_stays_out_of_debug_output() {
        let search = Search {
            matching: Matching::Fuzzy("secretive".to_owned()),
            after: None,
            limit: 5,
        };
        let shown = format!("{search:?}");
        assert!(!shown.contains("secretive"), "{shown}");
        assert!(shown.contains("9 chars"), "{shown}");
    }
}
