use serde_json::{Map, Value};

pub(super) enum Field<S: 'static> {
    Toggle(fn(&mut S) -> &mut bool),
    Choice(fn(&mut S) -> &mut usize, &'static [&'static str]),
}

impl<S> Clone for Field<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for Field<S> {}

pub(super) struct Setting<S: 'static> {
    pub key: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub field: Field<S>,
}

pub(super) const fn toggle<S>(key: &'static str, label: &'static str, help: &'static str, field: fn(&mut S) -> &mut bool) -> Setting<S> {
    Setting { key, label, help, field: Field::Toggle(field) }
}

pub(super) const fn choice<S>(
    key: &'static str,
    label: &'static str,
    help: &'static str,
    field: fn(&mut S) -> &mut usize,
    choices: &'static [&'static str],
) -> Setting<S> {
    Setting { key, label, help, field: Field::Choice(field, choices) }
}

impl<S: Copy + Default> Setting<S> {
    pub fn value(&self, mut settings: S) -> &'static str {
        match self.field {
            Field::Toggle(field) => super::on_off(*field(&mut settings)),
            Field::Choice(field, choices) => choices[*field(&mut settings)],
        }
    }

    pub fn change(&self, settings: &mut S, backwards: bool) {
        match self.field {
            Field::Toggle(field) => {
                let enabled = field(settings);
                *enabled = !*enabled;
            }
            Field::Choice(field, choices) => {
                let selected = field(settings);
                *selected = super::cycle(*selected, choices.len(), backwards);
            }
        }
    }

    pub fn reset(&self, settings: &mut S) {
        let mut defaults = S::default();
        match self.field {
            Field::Toggle(field) => *field(settings) = *field(&mut defaults),
            Field::Choice(field, _) => *field(settings) = *field(&mut defaults),
        }
    }

    pub fn load(&self, settings: &mut S, stored: &Value) {
        match self.field {
            Field::Toggle(field) => {
                if let Some(enabled) = stored[self.key].as_bool() {
                    *field(settings) = enabled;
                }
            }
            Field::Choice(field, choices) => {
                if let Some(index) = choices.iter().position(|&choice| Some(choice) == stored[self.key].as_str()) {
                    *field(settings) = index;
                }
            }
        }
    }

    pub fn save(&self, settings: S, stored: &mut Map<String, Value>) {
        let value = self.value(settings);
        let value = match self.field {
            Field::Toggle(_) => Value::Bool(value == "on"),
            Field::Choice(..) => Value::from(value),
        };
        stored.insert(self.key.to_owned(), value);
    }
}
