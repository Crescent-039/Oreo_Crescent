//! Small, replaceable orchestration records. The caller still owns the
//! particular job or journal. Immutable evidence keeps its create-only path.
use super::*;
use std::time::Duration;

/// A Windows reader can open status.json without FILE_SHARE_DELETE, even if
/// it only reads for a few milliseconds. Keep the already flushed temp file
/// and retry the rename. Never truncate the last good record or rerun a step.
pub(super) fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    replace_checked(path, bytes, || Ok(()))
}

/// Callers with an expected revision must compare it immediately before
/// each rename. Another writer may change or remove it during a retry.
pub(super) fn replace_checked(
    path: &Path,
    bytes: &[u8],
    check: impl Fn() -> Result<()>,
) -> Result<()> {
    let parent = path.parent().context("record needs a directory")?;
    let mut task = tempfile::NamedTempFile::new_in(parent)?;
    task.write_all(bytes)?;
    task.as_file().sync_all()?;
    publish(task, path, check, std::thread::sleep).with_context(|| {
        format!(
            "cannot replace workflow record {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        )
    })
}

fn publish(
    mut staged: tempfile::NamedTempFile,
    path: &Path,
    check: impl Fn() -> Result<()>,
    mut pause: impl FnMut(Duration),
) -> Result<()> {
    // A periodic reader may leave the destination open for a rename
    // for only a few milliseconds. Long backoffs can miss every gap.
    // Bound both wall time and attempts, well below the writer lock wait.
    let start = std::time::Instant::now();
    let mut retries = 120;
    loop {
        match fs::symlink_metadata(path) {
            Ok(_) => {
                let target = plain(path)?;
                ensure!(target.is_file(), "expected a regular workflow record");
                #[cfg(windows)]
                ensure!(
                    !target.permissions().readonly(),
                    "read-only workflow record"
                );
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        check()?;
        match staged.persist(path) {
            Ok(_) => return Ok(()),
            Err(e) => {
                if cfg!(windows)
                    && matches!(e.error.raw_os_error(), Some(5 | 32 | 33))
                    && retries > 0
                    && start.elapsed() < Duration::from_millis(750)
                {
                    retries -= 1;
                    staged = e.file;
                    pause(Duration::from_millis(6));
                    continue;
                }
                return Err(e.error.into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journal_never_replaces_a_directory_or_leaves_partial_files() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("status.json");
        fs::create_dir(&path)?;
        assert!(replace(&path, b"new").is_err());
        assert!(path.is_dir());
        assert_eq!(fs::read_dir(temp.path())?.count(), 1);
        Ok(())
    }

    #[cfg(windows)]
    fn pin(path: &Path) -> Result<File> {
        use std::os::windows::fs::OpenOptionsExt;
        // A long-lived reader permits reads and writes but no rename.
        Ok(File::options().read(true).share_mode(1 | 2).open(path)?)
    }

    #[cfg(windows)]
    #[test]
    fn journal_retries_only_the_rename_while_readers_hold_the_old_record() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("status.json");
        replace(&path, b"previous")?;
        let mut reader = Some(pin(&path)?);
        let mut next = tempfile::NamedTempFile::new_in(temp.path())?;
        next.write_all(b"replacement")?;
        next.as_file().sync_all()?;
        publish(
            next,
            &path,
            || Ok(()),
            |_| {
                assert_eq!(fs::read(&path).unwrap(), b"previous");
                drop(reader.take());
            },
        )?;
        assert!(reader.is_none());
        assert_eq!(fs::read(&path)?, b"replacement");
        assert_eq!(fs::read_dir(temp.path())?.count(), 1);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn journal_does_not_skip_a_periodic_readers_short_release_window() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("status.json");
        replace(&path, b"before")?;
        let mut reader = Some(pin(&path)?);
        let mut staged = tempfile::NamedTempFile::new_in(temp.path())?;
        staged.write_all(b"after")?;
        let mut elapsed = Duration::ZERO;
        publish(
            staged,
            &path,
            || Ok(()),
            |wait| {
                elapsed += wait;
                if (90..107).contains(&elapsed.as_millis()) {
                    drop(reader.take());
                }
            },
        )?;
        assert!(reader.is_none());
        assert_eq!(fs::read(&path)?, b"after");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn journal_preserves_an_external_edit_or_removal_during_retry() -> Result<()> {
        for remove in [false, true] {
            let temp = tempfile::tempdir()?;
            let path = temp.path().join("plan.json");
            replace(&path, b"original")?;
            let mut reader = Some(pin(&path)?);
            let mut next = tempfile::NamedTempFile::new_in(temp.path())?;
            next.write_all(b"planned")?;
            let result = publish(
                next,
                &path,
                || {
                    ensure!(read_bounded(&path, 128)? == b"original", "changed plan");
                    Ok(())
                },
                |_| {
                    drop(reader.take().expect("one blocked rename"));
                    if remove {
                        fs::remove_file(&path).unwrap();
                    } else {
                        fs::write(&path, b"external").unwrap();
                    }
                },
            );
            assert!(reader.is_none());
            assert!(result.is_err());
            if remove {
                assert!(!path.try_exists()?);
            } else {
                assert_eq!(fs::read(&path)?, b"external");
            }
            assert_eq!(fs::read_dir(temp.path())?.count(), usize::from(!remove));
        }
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn journal_keeps_the_previous_record_if_the_reader_never_releases() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("repair.json");
        replace(&path, b"old")?;
        let _reader = pin(&path)?;
        let mut next = tempfile::NamedTempFile::new_in(temp.path())?;
        next.write_all(b"new")?;
        let mut delay = Duration::ZERO;
        let e = publish(next, &path, || Ok(()), |d| delay += d).unwrap_err();
        assert!(matches!(
            e.downcast_ref::<std::io::Error>().unwrap().raw_os_error(),
            Some(5 | 32 | 33)
        ));
        assert!(delay > Duration::ZERO && delay < Duration::from_secs(1));
        assert_eq!(fs::read(&path)?, b"old");
        assert_eq!(fs::read_dir(temp.path())?.count(), 1);
        Ok(())
    }
}
