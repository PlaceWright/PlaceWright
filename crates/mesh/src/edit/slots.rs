//! Things kept by numbers that are never given twice.

#[derive(Clone, Debug)]
pub(super) struct Slots<T> {
    /// How many numbers were given before the first of these.
    before: u32,
    items: Vec<Option<T>>,
    live: usize,
}

impl<T> Default for Slots<T> {
    fn default() -> Self {
        Slots {
            before: 0,
            items: Vec::new(),
            live: 0,
        }
    }
}

impl<T> Slots<T> {
    fn at(&self, number: u32) -> Option<usize> {
        Some(number.checked_sub(self.before)?.checked_sub(1)? as usize)
    }

    /// Keeps a thing and gives its number, from 1.
    pub fn add(&mut self, item: T) -> u32 {
        self.items.push(Some(item));
        self.live += 1;
        self.before + self.items.len() as u32
    }

    pub fn get(&self, number: u32) -> Option<&T> {
        self.items.get(self.at(number)?)?.as_ref()
    }

    pub fn get_mut(&mut self, number: u32) -> Option<&mut T> {
        let at = self.at(number)?;
        self.items.get_mut(at)?.as_mut()
    }

    /// Puts another in the place of one there is.
    pub fn set(&mut self, number: u32, item: T) {
        if let Some(old) = self.get_mut(number) {
            *old = item;
        }
    }

    pub fn remove(&mut self, number: u32) -> Option<T> {
        let at = self.at(number)?;
        let gone = self.items.get_mut(at)?.take()?;
        self.live -= 1;
        if self.live == 0 {
            self.clear();
        }
        Some(gone)
    }

    /// Lets all go. Their numbers are not given again.
    pub fn clear(&mut self) {
        self.before += self.items.len() as u32;
        self.items.clear();
        self.live = 0;
    }

    pub fn len(&self) -> usize {
        self.live
    }

    pub fn iter(&self) -> impl Iterator<Item = (u32, &T)> {
        let numbered = (self.before + 1..).zip(&self.items);
        numbered.filter_map(|(number, item)| Some((number, item.as_ref()?)))
    }

    pub fn numbers(&self) -> impl Iterator<Item = u32> + '_ {
        self.iter().map(|(number, _)| number)
    }

    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.items.iter().flatten()
    }
}
