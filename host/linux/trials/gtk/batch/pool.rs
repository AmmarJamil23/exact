//! A window keeps a bounded set of images. A texture can outlive that window.
use std::sync::Arc;

const LIMIT: usize = 4;

pub(super) struct Pool<T>(Vec<Arc<T>>);
impl<T> Default for Pool<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> Pool<T> {
    pub(super) fn acquire(
        &mut self,
        ready: impl Fn(&T) -> bool,
        fits: impl Fn(&T) -> bool,
        new: impl FnOnce() -> Option<T>,
    ) -> Option<&mut Arc<T>> {
        let mut spare = None;
        for (index, entry) in self.0.iter().enumerate() {
            if Arc::strong_count(entry) != 1 || !ready(entry) {
                continue;
            }
            if fits(entry) {
                return self.0.get_mut(index);
            }
            spare.get_or_insert(index);
        }
        if let Some(index) = spare {
            self.0[index] = Arc::new(new()?);
            self.0.get_mut(index)
        } else if self.0.len() < LIMIT {
            self.0.push(Arc::new(new()?));
            self.0.last_mut()
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_fill_pool_refuses_busy_images_and_reuses_released_ones() {
        let mut pool = Pool::<usize>::default();
        let get = |pool: &mut Pool<usize>, size| {
            pool.acquire(|_| true, |n| *n == size, || Some(size))
                .map(|slot| slot.clone())
        };
        let mut textures = (0..4)
            .map(|_| get(&mut pool, 32).unwrap())
            .collect::<Vec<_>>();
        assert!(get(&mut pool, 32).is_none());
        assert!(get(&mut pool, 64).is_none());
        let address = Arc::as_ptr(&textures[2]);
        drop(textures.remove(2));
        assert!(pool.acquire(|_| false, |_| true, || panic!()).is_none());
        let same = pool.acquire(|_| true, |n| *n == 32, || panic!()).unwrap();
        assert_eq!(Arc::as_ptr(same), address);
        assert!(pool.acquire(|_| true, |_| false, || None).is_none());
        assert_eq!(Arc::as_ptr(&get(&mut pool, 32).unwrap()), address);
        let resized = get(&mut pool, 64).unwrap();
        drop(pool);
        assert_eq!(*resized, 64);
        assert!(textures.iter().all(|n| **n == 32));
    }
}
