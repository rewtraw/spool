//! Spool as it is published: with no modules. See [`spool::modules`].

fn main() -> anyhow::Result<()> {
    spool::cli::run(Default::default())
}
