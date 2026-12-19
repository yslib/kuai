use kuai_executor::runtime::{Io, Resources, Runtime};
use std::{fs::OpenOptions, io, path::Path};

#[test]
fn handles_belong_to_their_file_table_or_call() {
    let mut first = Resources::default();
    let mut second = Resources::default();
    let (mut input, mut output, mut error) = (io::empty(), Vec::new(), io::sink());
    let mut io = Io::new(&mut input, &mut output, &mut error);
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/stream.txt");
    let mut options = OpenOptions::new();
    options.read(true);
    let (file, stdout) = {
        let mut runtime = Runtime::new(&mut first, &mut io);
        let file = runtime.open(&path, &options).unwrap();
        let mut byte = [0];
        runtime.read(&file, &mut byte).unwrap();
        assert_eq!(byte, *b"a");
        (file, runtime.stdout())
    };
    let mut byte = [0];
    {
        let mut runtime = Runtime::new(&mut second, &mut io);
        let other = runtime.open(&path, &options).unwrap();
        assert!(runtime.read(&file, &mut byte).is_err());
        assert!(runtime.write_all(&stdout, b"foreign").is_err());
        runtime.read(&other, &mut byte).unwrap();
        assert_eq!(byte, *b"a");
    }
    let mut runtime = Runtime::new(&mut first, &mut io);
    assert!(runtime.write_all(&stdout, b"stale").is_err());
    runtime.read(&file, &mut byte).unwrap();
    assert_eq!(byte, *b"b");
    runtime.close(&file).unwrap();
    let _next = runtime.open(&path, &options).unwrap();
    assert!(runtime.read(&file, &mut byte).is_err());
    assert!(output.is_empty());
}
