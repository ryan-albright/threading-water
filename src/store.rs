use std::{self, collections::HashMap};

enum Operation {
    Get { key: String },
    Put { key: String, value: Vec<u8> },
    Delete { key: String },
}

struct Store {
    data: HashMap<String, Vec<u8>>,
}

impl Store {
    fn new() -> Store {
        Store {
            data: HashMap::new(),
        }
    }

    fn apply(&mut self, op: Operation) -> Option<Vec<u8>> {
        match op {
            Operation::Get { key } => self.data.get(&key).cloned(),
            Operation::Put { key, value } => self.data.insert(key, value),
            Operation::Delete { key } => self.data.remove(&key),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_store_operations() {
        let mut store = Store::new();

        // put, put again, get, delete, delete again
        let key = String::from("a");
        let val_1 = b"shiny".to_vec();
        let val_2 = b"object".to_vec();

        assert!(
            store
                .apply(Operation::Put {
                    key: key.clone(),
                    value: val_1.clone()
                })
                .is_none()
        );
        assert_eq!(
            store.apply(Operation::Put {
                key: key.clone(),
                value: val_2.clone()
            }),
            Some(val_1)
        );
        assert_eq!(
            store.apply(Operation::Get { key: key.clone() }),
            Some(val_2.clone())
        );
        assert_eq!(
            store.apply(Operation::Delete { key: key.clone() }),
            Some(val_2)
        );
        assert!(store.apply(Operation::Delete { key: key }).is_none());
    }
}
