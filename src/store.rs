use std::{self, collections::HashMap};

#[derive(Clone, Debug)]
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
    use crate::rng::XorShift64;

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
        assert!(store.apply(Operation::Delete { key }).is_none());
    }

    fn generate_operation(rng: &mut XorShift64) -> Operation {
        let keys = [String::from("a"), String::from("b"), String::from("c")];
        let values = [b"".to_vec(), b"shiny".to_vec(), b"object".to_vec()];

        let key = keys[rng.below(3) as usize].clone();
        let value = values[rng.below(3) as usize].clone();
        let state = rng.below(3);
        match state {
            0 => Operation::Get { key },
            1 => Operation::Delete { key },
            2 => Operation::Put {
                key,
                value,
            },
            _ => {
                panic!("Uknown state generated: {}.", state)
            }
        }
    }

    #[test]
    fn operation_sequence_valid() {
        let mut store = Store::new();
        let mut true_store = HashMap::<String, Vec<u8>>::new();
        // todo: loop over other seeds
        let mut rng = XorShift64::new(47);

        for _ in 0..1000 {
            let random_operation = generate_operation(&mut rng);
            let val = store.apply(random_operation.clone());
            let true_val = match random_operation {
                Operation::Delete { key } => {
                    true_store.remove(&key)
                }
                Operation::Get { key } => {
                    true_store.get(&key).cloned()
                }
                Operation::Put { key, value } => {
                    true_store.insert(key, value)
                }
            };
            assert_eq!(val, true_val, "");
        }
    }
}
