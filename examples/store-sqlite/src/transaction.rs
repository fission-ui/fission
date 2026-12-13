use fission::sql::{SqlMigration, SqlMigrations, SqlStatement, SqlTransaction};

pub fn schema() -> SqlMigrations {
    let mut migrations = SqlMigrations::new();
    migrations
        .add(SqlMigration::new(
            1,
            "create projects and audit",
            "CREATE TABLE projects(id INTEGER PRIMARY KEY, name TEXT NOT NULL);
             CREATE TABLE audit(id INTEGER PRIMARY KEY, message TEXT NOT NULL);",
        ))
        .expect("migration versions are unique");
    migrations
}

pub fn create(name: &str) -> SqlTransaction {
    let mut transaction = new_project(name);
    append_audit(&mut transaction, "Project created");
    transaction
}

pub fn recent() -> SqlStatement {
    SqlStatement::new("SELECT id, name FROM projects ORDER BY id DESC LIMIT 20")
}

pub fn new_project(name: impl Into<String>) -> SqlTransaction {
    SqlTransaction::new()
        .with_execute(SqlStatement::new("INSERT INTO projects(name) VALUES (?1)").bind(name.into()))
}

/// A separate application module can add work to the caller's transaction.
pub fn append_audit(transaction: &mut SqlTransaction, message: impl Into<String>) {
    transaction
        .execute(SqlStatement::new("INSERT INTO audit(message) VALUES (?1)").bind(message.into()));
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::state::{decode, Project};
    use fission::sqlite::SqliteStore;
    use fission::store::SqlStoreProvider;
    use pollster::block_on;

    #[test]
    fn migrations_are_repeatable_and_the_project_and_audit_survive_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("projects.sqlite");
        let name = "D'Angelo's library'); DROP TABLE audit; --";
        {
            let store = SqliteStore::open(&db).unwrap();
            block_on(store.migrate(schema())).unwrap();
            block_on(store.transaction(create(name))).unwrap();
        }
        let store = SqliteStore::open(&db).unwrap();
        block_on(store.migrate(schema())).unwrap();
        let rows = block_on(store.query(recent().into())).unwrap();
        assert_eq!(
            decode(&rows).unwrap(),
            [Project {
                id: 1,
                name: name.into()
            }]
        );
        let audit =
            block_on(store.query(SqlStatement::new("SELECT message FROM audit").into())).unwrap();
        assert_eq!(audit.rows.len(), 1);
        assert_eq!(
            audit.rows[0].get::<String>("message").unwrap(),
            "Project created"
        );
    }

    #[test]
    fn a_failed_audit_rolls_back_the_project_insert() {
        let store = SqliteStore::open_in_memory().unwrap();
        block_on(store.migrate(schema())).unwrap();
        let mut transaction = new_project("Not committed");
        transaction.execute(SqlStatement::new(
            "INSERT INTO audit(message) VALUES (NULL)",
        ));
        assert!(block_on(store.transaction(transaction)).is_err());
        let rows = block_on(store.query(recent().into())).unwrap();
        assert!(rows.rows.is_empty());
    }
}
