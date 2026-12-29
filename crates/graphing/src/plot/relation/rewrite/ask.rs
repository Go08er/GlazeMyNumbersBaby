//! Rules that need what other rules find, without calling them.
//!
//! There are three layers of rules. To read an expression its parts are read
//! ([`super::read`]). The least and greatest value of one come from those of
//! what it is made of, once it is read ([`super::ends`]). Whether it can be 0
//! follows from both, and for a max from what each argument makes of the same
//! question ([`super::zero`]). A layer asks itself and those before it, never
//! one after it.

use super::{MOST_DEPTH, Rewriter};

/// What a layer can be asked.
pub(super) trait Question {
    /// Its default is what is known where nothing can be found out.
    type Answer: Default;

    /// Whether it is asked one level further down ([`MOST_DEPTH`]).
    fn is_deeper(&self) -> bool;
}

/// What a rule makes of a question, given the answers it asked for so far.
pub(super) enum Next<Q: Question> {
    /// It needs the answer to this as well: then it is asked again.
    Ask(Q),
    /// The answer is that to this, whatever was found so far.
    As(Q),
    Is(Q::Answer),
}

/// A question that waits for the answers to others.
struct Open<Q: Question> {
    question: Q,
    answers: Vec<Q::Answer>,
    depth: usize,
}

impl Rewriter<'_> {
    /// The answer to `first` by the rules of its layer.
    pub(super) fn answer<Q: Question>(
        &mut self,
        first: Q,
        rules: impl Fn(&mut Self, &mut Q, &mut Vec<Q::Answer>) -> Next<Q>,
    ) -> Q::Answer {
        let above = self.depth;
        let mut open: Vec<Open<Q>> = Vec::new();
        let mut next = Next::Ask(first);
        loop {
            let answer = match next {
                Next::Ask(question) => {
                    let depth = self.depth + usize::from(question.is_deeper());
                    let answers = Vec::new();
                    if depth <= MOST_DEPTH {
                        open.push(Open {
                            question,
                            answers,
                            depth,
                        });
                        None
                    } else {
                        Some(Q::Answer::default())
                    }
                }
                Next::As(question) => {
                    let last = open.last_mut().expect("the one it stands for");
                    last.question = question;
                    last.answers.clear();
                    None
                }
                Next::Is(answer) => {
                    open.pop();
                    Some(answer)
                }
            };
            let Some(last) = open.last_mut() else {
                self.depth = above;
                return answer.expect("the answer to the first");
            };
            last.answers.extend(answer);
            self.depth = last.depth;
            next = rules(self, &mut last.question, &mut last.answers);
        }
    }
}
