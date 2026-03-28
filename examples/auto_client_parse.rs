use tlog_rust::config_parser::ConfigParser;
use tlog_rust::error::Result;

fn main() -> Result<()> {
    let mut parser = ConfigParser::new();
    let config = parser.parse_file("examples/auto_client.properties")?;

    println!("=== Parsed auto_client.properties ===");
    println!("Root level: {:?}", config.root.level);
    println!("Root appenders: {:?}", config.root.appenders);
    println!("Flush interval: {}ms", config.flush_interval_ms);
    println!();

    println!("Loggers ({}):", config.loggers.len());
    for (name, logger) in &config.loggers {
        println!(
            "  {}: level={:?}, appenders={:?}, additivity={:?}",
            name, logger.level, logger.appenders, logger.additivity
        );
    }
    println!();

    println!("Appenders ({}):", config.appenders.len());
    for (name, appender) in &config.appenders {
        println!(
            "  {}: kind={}, threshold={}, layout={}, file={:?}, max_size={:?}, max_backup={:?}",
            name,
            appender.kind,
            appender.threshold,
            appender.layout,
            appender.file_path,
            appender.max_file_size,
            appender.max_backup_index
        );
    }
    println!();

    if !parser.warnings().is_empty() {
        println!("Warnings ({}):", parser.warnings().len());
        for warn in parser.warnings() {
            println!("  WARNING: {}", warn);
        }
    } else {
        println!("No warnings");
    }

    Ok(())
}
