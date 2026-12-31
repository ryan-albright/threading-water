use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream},
    process::{self, Child, ChildStderr, ChildStdin, ChildStdout, ExitStatus, Stdio},
    sync::mpsc::{self, RecvTimeoutError},
    thread::{self, sleep},
    time::{Duration, Instant},
};

struct ServerProcess {
    child: Child,
    address: SocketAddr,
    stdin: ChildStdin,
    stdout: Option<BufReader<ChildStdout>>,
    stderr: ChildStderr,
}

impl Drop for ServerProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const TIME_LIMIT: Duration = Duration::from_secs(3);
const ANY_FREE_PORT: u16 = 0;

fn start_server() -> ServerProcess {
    let placeholder_address = SocketAddr::from(([127, 0, 0, 1], ANY_FREE_PORT));
    let mut child = process::Command::new(env!("CARGO_BIN_EXE_server"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env("SERVER_PORT", ANY_FREE_PORT.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("Server binary should open");

    let stdin = child.stdin.take().expect("stdin should pipe");
    let stdout = child.stdout.take().expect("stdout should pipe");
    let stderr = child.stderr.take().expect("stderr should pipe");
    let mut process = ServerProcess {
        child,
        address: placeholder_address,
        stdin,
        stdout: Some(BufReader::new(stdout)),
        stderr,
    };

    let (tx, rx) = mpsc::channel::<(BufReader<ChildStdout>, String)>();

    let mut reader = process
        .stdout
        .take()
        .expect("Server stdout should not already be taken");

    thread::spawn(move || {
        let mut server_output = String::new();

        reader
            .read_line(&mut server_output)
            .expect("Should read server's first stdout line");

        let _ = tx.send((reader, server_output));
    });

    let (reader, bind_confirmation) = match rx.recv_timeout(TIME_LIMIT) {
        Ok(t) => t,
        Err(RecvTimeoutError::Timeout) => {
            panic!("Server did not print anything within {TIME_LIMIT:?}")
        }
        Err(RecvTimeoutError::Disconnected) => panic!("Reader thread ended without sending"),
    };

    process.address = parse_listening_line(&bind_confirmation);
    process.stdout = Some(reader);
    process
}

fn parse_listening_line(input: &str) -> SocketAddr {
    input
        .trim()
        .strip_prefix("Listening on ")
        .unwrap_or_else(|| panic!("Prefix should match {input:?}"))
        .parse()
        .unwrap_or_else(|_| panic!("Failed to parse {input:?}"))
}

fn build_request(method: &str, key: &str, value: Option<Vec<u8>>) -> Vec<u8> {
    let body = value.unwrap_or_default();
    let head = format!(
        "{method} /kv/{key} HTTP/1.1\r\n\
        Content-Length: {}\r\n\
        \r\n\
        ",
        body.len()
    );

    [head.into_bytes(), body].concat()
}

fn split_response(response: &[u8]) -> Option<(&[u8], &[u8])> {
    let i = response.windows(4).position(|w| w == b"\r\n\r\n")?;
    Some((&response[..i], &response[i + 4..]))
}

impl ServerProcess {
    fn send(&self, request: impl AsRef<[u8]>) -> TcpStream {
        let mut connection = TcpStream::connect(self.address)
            .unwrap_or_else(|e| panic!("Server should accept connection at {}: {e}", self.address));

        connection
            .write_all(request.as_ref())
            .expect("Should write request to server");

        connection
    }

    fn read(&self, mut connection: TcpStream) -> Vec<u8> {
        let mut response = Vec::new();
        connection
            .read_to_end(&mut response)
            .expect("Should read full response");

        response
    }

    fn execute(&self, method: &str, key: &str, value: Option<Vec<u8>>) -> Vec<u8> {
        let request = build_request(method, key, value);
        let connection = self.send(request);
        self.read(connection)
    }

    fn wait_for_exit(&mut self, time_limit: Duration) -> ExitStatus {
        let deadline = Instant::now() + time_limit;
        loop {
            match self
                .child
                .try_wait()
                .expect("Polling server process should succeed")
            {
                Some(status) => return status,
                None => {
                    if Instant::now() > deadline {
                        panic!("Server failed to exit within {time_limit:?}")
                    }
                    sleep(Duration::from_millis(25));
                }
            }
        }
    }

    fn write_stdin(&mut self, input: &str) {
        self.stdin
            .write_all(input.as_bytes())
            .expect("Write to server's stdin should succeed");
    }

    fn read_stdout(&mut self) -> String {
        let mut output = String::new();
        self.stdout
            .as_mut()
            .expect("Server stdout should not already be taken")
            .read_to_string(&mut output)
            .expect("Should read stdout to EOF");
        output
    }

    fn read_stderr(&mut self) -> String {
        let mut output = String::new();
        self.stderr
            .read_to_string(&mut output)
            .expect("Should read stderr to EOF");
        output
    }
}

fn assert_response(response: &str, expected_status_line: &str, body_contains: &str) {
    assert!(response.starts_with(expected_status_line), "{response}");
    assert!(response.contains(body_contains), "{response}");
}

#[test]
fn bad_get_returns_404_page() {
    let server_process = start_server();
    let request = "GET /a HTTP/1.1\r\nContent-Length: 0\r\n\r\n"
        .to_string()
        .into_bytes();
    let connection = server_process.send(request);
    let response_bytes = server_process.read(connection);
    let response = String::from_utf8(response_bytes).unwrap();

    assert_response(
        &response,
        "HTTP/1.1 404 NOT FOUND",
        "<p>Sorry, I don't know what you're asking for.</p>",
    );
}

macro_rules! response_tests{
    ( $( $name:ident, $request:expr, $status_line:expr, $body_snippet: expr ),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                let server_process = start_server();
                let connection = server_process.send($request);
                let response_bytes = server_process.read(connection);
                let response = String::from_utf8(response_bytes).unwrap();
                assert_response(&response, $status_line, $body_snippet);
            }
        )*
    };
}

response_tests! {
    unknown_method_returns_405,
    build_request("POST", "a", Some(b"hello world!".to_vec())),
    "HTTP/1.1 405 METHOD NOT ALLOWED",
    "<p>Sorry, I don't support this method.</p>",

    header_without_colon_returns_400,
    "GET / HTTP/1.1\r\nNoColon\r\n\r\n",
    "HTTP/1.1 400 BAD REQUEST",
    "<p>Sorry, I can't read your request.</p>",

    missing_path_returns_400,
    "GET\r\n\r\n",
    "HTTP/1.1 400 BAD REQUEST",
    "<p>Sorry, I can't read your request.</p>",

    unparseable_content_length_returns_400,
    "GET /kv/a HTTP/1.1\r\nContent-Length: abc\r\n\r\n",
    "HTTP/1.1 400 BAD REQUEST",
    "<p>Sorry, I can't read your request.</p>",

    oversized_content_length_returns_400,
    "PUT /kv/b HTTP/1.1\r\nContent-Length: 2000000\r\n\r\n",
    "HTTP/1.1 400 BAD REQUEST",
    "<p>Sorry, I can't read your request.</p>",

    empty_request_returns_400,
    "\r\n\r\n",
    "HTTP/1.1 400 BAD REQUEST",
    "<p>Sorry, I can't read your request.</p>",
}

#[test]
fn oversized_request_returns_400_page() {
    let server_process = start_server();

    let big_value = "d".repeat(10 * 1024);
    let request = build_request("GET", &big_value, None);

    let connection = server_process.send(request);
    let response_bytes = server_process.read(connection);
    let response = String::from_utf8(response_bytes).unwrap();

    assert_response(
        &response,
        "HTTP/1.1 400 BAD REQUEST",
        "<p>Sorry, I can't read your request.</p>",
    );
}

#[test]
fn missing_blank_line_returns_408_page() {
    let server_process = start_server();

    let request = "GET / HTTP/1.1\r\n".to_string().into_bytes();

    let connection = server_process.send(request);
    let response_bytes = server_process.read(connection);
    let response = String::from_utf8(response_bytes).unwrap();

    assert_response(
        &response,
        "HTTP/1.1 408 REQUEST TIMEOUT",
        "<p>Sorry, I did not receive your request in time.</p>",
    );
}

#[test]
fn oversized_header_returns_400_page() {
    let server_process = start_server();

    let big_value = "d".repeat(10 * 1024);
    let request = format!("GET / HTTP/1.1\r\nX-Big: {big_value}\r\n\r\n").into_bytes();

    let connection = server_process.send(request);
    let response_bytes = server_process.read(connection);
    let response = String::from_utf8(response_bytes).unwrap();

    assert_response(
        &response,
        "HTTP/1.1 400 BAD REQUEST",
        "<p>Sorry, I can't read your request.</p>",
    );
}

#[test]
fn q_input_shuts_down_server() {
    let mut server_process = start_server();

    server_process.write_stdin("q\n");
    let status = server_process.wait_for_exit(TIME_LIMIT);
    assert_eq!(status.code(), Some(0), "{status}");

    let output = server_process.read_stdout();
    assert!(output.contains("Shutdown complete."), "{output}");
}

#[test]
fn store_roundtrip() {
    let server_process = start_server();

    let key = "hello,";
    let value = b" world!".to_vec();

    let put_response = server_process.execute("PUT", key, Some(value.clone()));
    let (header, body) = split_response(&put_response).unwrap();

    assert!(
        str::from_utf8(header).is_ok_and(|s| s.contains("HTTP/1.1 201 CREATED")),
        "{:?}",
        String::from_utf8_lossy(header)
    );
    assert_eq!(body, Vec::new());

    let get_response = server_process.execute("GET", key, None);
    let (header, body) = split_response(&get_response).unwrap();

    assert!(
        str::from_utf8(header).is_ok_and(|s| s.contains("HTTP/1.1 200 OK")),
        "{:?}",
        String::from_utf8_lossy(header)
    );
    assert_eq!(body, value.clone(), "{:?}", String::from_utf8_lossy(body));

    let put_again_response = server_process.execute("PUT", key, Some(value.clone()));
    let (header, body) = split_response(&put_again_response).unwrap();

    assert!(
        str::from_utf8(header).is_ok_and(|s| s.contains("HTTP/1.1 200 OK")),
        "{:?}",
        String::from_utf8_lossy(header)
    );
    assert_eq!(body, value.clone(), "{:?}", String::from_utf8_lossy(body));

    let del_response = server_process.execute("DELETE", key, None);
    let (header, body) = split_response(&del_response).unwrap();

    assert!(
        str::from_utf8(header).is_ok_and(|s| s.contains("HTTP/1.1 200 OK")),
        "{:?}",
        String::from_utf8_lossy(header)
    );
    assert_eq!(body, value, "{:?}", String::from_utf8_lossy(body));

    let bad_get_response = server_process.execute("GET", key, None);
    let (header, body) = split_response(&bad_get_response).unwrap();

    assert!(
        str::from_utf8(header).is_ok_and(|s| s.contains("HTTP/1.1 404 NOT FOUND")),
        "{:?}",
        String::from_utf8_lossy(header)
    );
    assert_eq!(body, Vec::new());

    let bad_del_response = server_process.execute("DELETE", key, None);
    let (header, body) = split_response(&bad_del_response).unwrap();

    assert!(
        str::from_utf8(header).is_ok_and(|s| s.contains("HTTP/1.1 404 NOT FOUND")),
        "{:?}",
        String::from_utf8_lossy(header)
    );
    assert_eq!(body, Vec::new());
}
