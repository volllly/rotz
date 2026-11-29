use std::{
  fs,
  marker::PhantomData,
  path::{Path, PathBuf},
};

use crossterm::style::{Attribute, Stylize};
use miette::{Diagnostic, Result};
use tap::Pipe;
#[cfg(feature = "profiling")]
use tracing::instrument;
use velcro::hash_map;

use super::Command;
use crate::{
  helpers,
  state::{self},
};
use wax::Pattern;

#[derive(thiserror::Error, Diagnostic, Debug)]
enum Error {
  #[error("Could not remove link from \"{0}\" to \"{1}\"")]
  #[diagnostic(code(unlink::remove))]
  RemovingLink(PathBuf, PathBuf, #[source] std::io::Error),

  #[error("Could not copy source file from \"{0}\" to \"{1}\"")]
  #[diagnostic(code(unlink::copy))]
  CopyingSource(PathBuf, PathBuf, #[source] std::io::Error),

  #[error("The destination \"{0}\" does not exist or is not a file")]
  #[diagnostic(code(unlink::not_found), help("Try using the --force flag to ignore"))]
  DestinationNotFound(PathBuf),
}

pub(crate) struct Unlink<'a> {
  _phantom: PhantomData<&'a ()>,
}

impl<'a> Unlink<'a> {
  pub fn new(_config: crate::config::Config) -> Self {
    Self { _phantom: PhantomData }
  }
}

impl<'a> Command for Unlink<'a> {
  type Args = (crate::cli::Globals, crate::cli::Unlink, &'a state::Linked);
  type Result = Result<state::Linked>;

  #[cfg_attr(feature = "profiling", instrument)]
  fn execute(&self, (globals, unlink_command, linked): Self::Args) -> Self::Result {
    let dots = helpers::glob_from_vec(&unlink_command.dots, None)?;

    let mut new_linked = hash_map!();
    let mut errors = Vec::new();

    for (name, links) in linked.0.iter() {
      if !dots.is_match(name.as_str()) {
        // Keep non-matching dots in state as-is
        new_linked.insert(name.clone(), links.clone());
        continue;
      }

      println!("{}Unlinking {}{}\n", Attribute::Bold, name.as_str().dark_blue(), Attribute::Reset);

      let mut kept_links = hash_map!();
      let mut printed = false;

      for (to, from) in links {
        let to = helpers::resolve_home(to);

        // Check if destination exists
        if !to.exists() {
          if unlink_command.force {
            // Force mode: just remove from state, don't error
            if !printed {
              println!("  {} (already missing)", to.to_string_lossy().dark_yellow());
              printed = true;
            } else {
              println!("  {} (already missing)", to.to_string_lossy().dark_yellow());
            }
          } else {
            errors.push(Error::DestinationNotFound(to.clone()));
            kept_links.insert(to.clone(), from.clone());
            continue;
          }
        } else {
          if !printed {
            println!("  {} -> {}", from.to_string_lossy().dark_green(), to.to_string_lossy().dark_green());
            printed = true;
          } else {
            println!("  {} -> {}", from.to_string_lossy().dark_green(), to.to_string_lossy().dark_green());
          }

          let mut removed = true;

          if !globals.dry_run {
            // Remove the link (file or directory)
            if let Err(err) = remove_path(&to) {
              removed = false;
              if !unlink_command.force {
                errors.push(Error::RemovingLink(from.clone(), to.clone(), err));
                kept_links.insert(to.clone(), from.clone());
              }
            } else if unlink_command.with_copy {
              // Copy source to destination
              if let Err(err) = copy_source(from, &to) {
                removed = false;
                if !unlink_command.force {
                  errors.push(Error::CopyingSource(from.clone(), to.clone(), err));
                  kept_links.insert(to.clone(), from.clone());
                }
              }
            }
          }

          if removed {
            println!("  x {}", to.to_string_lossy().dark_green());
          }
        }
      }

      if printed {
        println!();
      }

      if !kept_links.is_empty() {
        new_linked.insert(name.clone(), kept_links);
      }
    }

    // If not in dry-run mode, report errors and update state; otherwise leave state untouched.
    if !globals.dry_run {
      helpers::join_err(errors)?;
      state::Linked(new_linked).pipe(Ok)
    } else {
      state::Linked(linked.0.clone()).pipe(Ok)
    }
  }
}

#[cfg_attr(feature = "profiling", instrument)]
fn remove_path(path: &Path) -> std::io::Result<()> {
  if path.is_dir() {
    fs::remove_dir_all(path)
  } else {
    fs::remove_file(path)
  }
}

#[cfg_attr(feature = "profiling", instrument)]
fn copy_source(from: &Path, to: &Path) -> std::io::Result<()> {
  if !from.exists() {
    return Err(std::io::Error::new(
      std::io::ErrorKind::NotFound,
      format!("Source file does not exist: {}", from.display()),
    ));
  }

  if let Some(parent) = to.parent() {
    fs::create_dir_all(parent)?;
  }

  fs::copy(from, to).map(|_| ())
}