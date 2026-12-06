use crate::call_model::action::Action;
use crate::call_model::error::CommandError;
use crate::call_model::input::Input;
use crate::call_model::model::CallModel;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transition {
    pub model: CallModel,
    pub actions: Vec<Action>,
}

impl CallModel {
    pub fn reduce(&self, input: Input) -> Result<Transition, CommandError> {
        let mut model = self.clone();
        let actions = model.apply(input)?;
        Ok(Transition { model, actions })
    }

    pub fn apply(&mut self, input: Input) -> Result<Vec<Action>, CommandError> {
        let mut next = self.clone();
        let mut actions = Vec::new();
        match input {
            Input::Command(command) => next.command(command, &mut actions)?,
            Input::Engine(event) => next.engine_input(event, &mut actions),
            Input::Reply(reply) => next.reply(reply, &mut actions),
        }
        *self = next;
        Ok(actions)
    }
}
