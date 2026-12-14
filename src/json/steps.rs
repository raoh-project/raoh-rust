use crate::issue::{Issue, Issues};
use crate::path::Path;
use std::sync::Arc;

type Transform<T> = Arc<dyn Fn(T) -> T + Send + Sync>;
type Check<T> = Arc<dyn Fn(&T) -> Option<Issue> + Send + Sync>;

/// One thing a built-in decoder does to its value: change it, which cannot fail, or check it,
/// which can and may carry a custom message. A check borrows the value rather than replacing it,
/// and gives the issue it finds, if any.
enum Step<T> {
    Transform(Transform<T>),
    Constraint {
        check: Check<T>,
        message: Option<String>,
    },
}

impl<T> Clone for Step<T> {
    fn clone(&self) -> Self {
        match self {
            Step::Transform(f) => Step::Transform(Arc::clone(f)),
            Step::Constraint { check, message } => Step::Constraint {
                check: Arc::clone(check),
                message: message.clone(),
            },
        }
    }
}

/// The transformations and constraints a built-in decoder applies to its value, in the order they
/// were added. The first constraint to fail stops the rest.
pub(crate) struct Steps<T> {
    steps: Vec<Step<T>>,
    base_message: Option<String>,
}

impl<T> Clone for Steps<T> {
    fn clone(&self) -> Self {
        Self {
            steps: self.steps.clone(),
            base_message: self.base_message.clone(),
        }
    }
}

impl<T> std::fmt::Debug for Steps<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Steps")
            .field("len", &self.steps.len())
            .field("base_message", &self.base_message)
            .finish()
    }
}

impl<T> Default for Steps<T> {
    fn default() -> Self {
        Self {
            steps: Vec::new(),
            base_message: None,
        }
    }
}

impl<T> Steps<T> {
    /// Adds a transformation.
    pub(crate) fn transform(&mut self, f: impl Fn(T) -> T + Send + Sync + 'static) {
        self.steps.push(Step::Transform(Arc::new(f)));
    }

    /// Adds a constraint that gives the issue it finds in the value, if any. Giving an issue is
    /// what makes the constraint fail, and the issue is moved to the path the value was read at.
    ///
    /// The type does not tie what the issue says to why it was given: a check can still compute
    /// its evidence twice, or give an issue whose evidence it did not use. Compute the violation
    /// once, decide by it, and put that same result in the issue.
    pub(crate) fn constraint(
        &mut self,
        check: impl Fn(&T) -> Option<Issue> + Send + Sync + 'static,
    ) {
        self.steps.push(Step::Constraint {
            check: Arc::new(check),
            message: None,
        });
    }

    /// Gives the most recent constraint, or the type check when there is none, a custom message.
    /// Transformations are passed over: they cannot fail, so a message on one would never show.
    pub(crate) fn set_message(&mut self, custom: String) {
        let latest = self.steps.iter_mut().rev().find_map(|step| match step {
            Step::Constraint { message, .. } => Some(message),
            Step::Transform(_) => None,
        });
        match latest {
            Some(message) => *message = Some(custom),
            None => self.base_message = Some(custom),
        }
    }

    /// An issue of the type check, with its custom message if one was given.
    pub(crate) fn base_issue(&self, issue: Issue) -> Issues {
        with_custom(issue, &self.base_message).into()
    }

    pub(crate) fn run(&self, mut value: T, path: &Path<'_>) -> Result<T, Issues> {
        for step in &self.steps {
            match step {
                Step::Transform(f) => value = f(value),
                Step::Constraint { check, message } => {
                    if let Some(issue) = check(&value) {
                        return Err(with_custom(issue.at(path.to_pointer()), message).into());
                    }
                }
            }
        }
        Ok(value)
    }
}

fn with_custom(issue: Issue, message: &Option<String>) -> Issue {
    match message {
        Some(message) => issue.with_message(message.clone()),
        None => issue,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::MetaValue;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn issue_unless_even(v: &i64) -> Option<Issue> {
        (v % 2 != 0).then(|| Issue::new("odd").with_meta("actual", *v))
    }

    #[test]
    fn each_constraint_is_called_once_whether_it_passes_or_fails() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut steps = Steps::default();
        let counted = Arc::clone(&calls);
        steps.constraint(move |v: &i64| {
            counted.fetch_add(1, Ordering::SeqCst);
            issue_unless_even(v)
        });
        assert_eq!(steps.run(2, &Path::ROOT).unwrap(), 2);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(steps.run(3, &Path::ROOT).is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_constraint_checks_the_value_the_transformations_before_it_made() {
        let mut steps = Steps::default();
        steps.transform(|v: i64| v + 1);
        steps.constraint(issue_unless_even);
        assert_eq!(steps.run(1, &Path::ROOT).unwrap(), 2);
        let issue = steps
            .run(2, &Path::ROOT)
            .unwrap_err()
            .into_iter()
            .next()
            .unwrap();
        assert_eq!(issue.meta()["actual"], MetaValue::from(3));
    }

    #[test]
    fn the_first_failing_constraint_stops_the_steps_after_it() {
        let later = Arc::new(AtomicUsize::new(0));
        let mut steps = Steps::default();
        steps.constraint(issue_unless_even);
        let counted = Arc::clone(&later);
        steps.constraint(move |_: &i64| {
            counted.fetch_add(1, Ordering::SeqCst);
            None
        });
        let issues = steps.run(1, &Path::ROOT).unwrap_err();
        assert_eq!(issues.len(), 1);
        assert_eq!(later.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn the_issue_found_goes_to_the_path_with_its_custom_message_and_its_meta_kept() {
        let mut steps = Steps::default();
        steps.constraint(issue_unless_even);
        steps.set_message("must be even".to_owned());
        let parent = Path::ROOT;
        let path = parent.key("n");
        let issue = steps.run(5, &path).unwrap_err().into_iter().next().unwrap();
        assert_eq!(issue.path().to_string(), "/n");
        assert_eq!(issue.code(), "odd");
        assert_eq!(issue.custom_message(), Some("must be even"));
        assert_eq!(issue.meta()["actual"], MetaValue::from(5));
    }
}
