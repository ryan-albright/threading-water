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

impl ServerProcess {
    fn send(&self, request: &str) -> TcpStream {
        let mut connection = TcpStream::connect(self.address)
            .unwrap_or_else(|e| panic!("Server should accept connection at {}: {e}", self.address));

        connection
            .write_all(request.as_bytes())
            .expect("Should write request to server");

        connection
    }

    fn read(&self, mut connection: TcpStream) -> String {
        let mut response = String::new();
        connection
            .read_to_string(&mut response)
            .expect("Should read full response");

        response
    }

    fn get(&self, path: &str) -> String {
        let request = format!("GET {path} HTTP/1.1\r\n\r\n");
        // let request = format!(
        //         "GET {path} HTTP/1.1\r\n\
        //         Host: {host}\r\n\
        //         Accept: text/html\r\n\
        //         Connection: close\r\n\
        //         \r\n"
        //     );
        let connection = self.send(&request);
        self.read(connection)
    }

    fn post(&self, path: &str, host: &str, body: &str) -> String {
        let request = format!(
            "POST {path} HTTP/1.1\r\n\
            Host: {host}\r\n\
            Content-Type: application/json\r\n\
            Content-Length: {}\r\n\
            \r\n\
            {}",
            body.len(),
            body
        );
        let connection = self.send(&request);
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
fn get_root_returns_hello_page() {
    let server_process = start_server();
    let response = server_process.get("/");

    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(response.contains("<p>Hi from Rust</p>"), "{response}");
}

#[test]
fn bad_get_returns_404_page() {
    let server_process = start_server();
    let response = server_process.get("/nope");

    assert!(response.starts_with("HTTP/1.1 404 NOT FOUND"), "{response}");
    assert!(
        response.contains("<p>Sorry, I don't know what you're asking for.</p>"),
        "{response}"
    );
}

macro_rules! response_tests{
    ( $( $name:ident, $request:expr, $status_line:expr, $body_snippet: expr ),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                let server_process = start_server();
                let connection = server_process.send($request);
                let response = server_process.read(connection);
                assert_response(&response, $status_line, $body_snippet);
            }
        )*
    };
}

response_tests! {
    unknown_method_returns_405_page,
    "DELETE / HTTP/1.1\r\n\r\n",
    "HTTP/1.1 405 METHOD NOT ALLOWED",
    "<p>Sorry, I don't support this method.</p>",

    post_to_sleep_returns_405_page,
    "POST /sleep HTTP/1.1\r\n\r\n",
    "HTTP/1.1 405 METHOD NOT ALLOWED",
    "<p>Sorry, I don't support this method.</p>",

    header_without_colon_returns_400_page,
    "GET / HTTP/1.1\r\nNoColon\r\n\r\n",
    "HTTP/1.1 400 BAD REQUEST",
    "<p>Sorry, I can't read your request.</p>",

    missing_path_returns_400_page,
    "GET\r\n\r\n",
    "HTTP/1.1 400 BAD REQUEST",
    "<p>Sorry, I can't read your request.</p>",

    unparseable_content_length_returns_400_page,
    "POST /echo HTTP/1.1\r\nContent-Length: abc\r\n\r\n",
    "HTTP/1.1 400 BAD REQUEST",
    "<p>Sorry, I can't read your request.</p>",

    oversized_content_length_returns_400_page,
    "POST /echo HTTP/1.1\r\nContent-Length: 2000000\r\n\r\n",
    "HTTP/1.1 400 BAD REQUEST",
    "<p>Sorry, I can't read your request.</p>",

    empty_request_returns_400_page,
    "\r\n\r\n",
    "HTTP/1.1 400 BAD REQUEST",
    "<p>Sorry, I can't read your request.</p>",
}

#[test]
fn oversized_request_returns_400_page() {
    let server_process = start_server();

    let big_value = "d".repeat(10 * 1024);
    let request = format!("GET /{big_value}");

    let connection = server_process.send(&request);
    let response = server_process.read(connection);

    assert!(
        response.starts_with("HTTP/1.1 400 BAD REQUEST"),
        "{response}"
    );
    assert!(
        response.contains("<p>Sorry, I can't read your request.</p>"),
        "{response}"
    );
}

#[test]
fn missing_blank_line_returns_408_page() {
    let server_process = start_server();

    let request = "GET / HTTP/1.1\r\n".to_string();

    let connection = server_process.send(&request);
    let response = server_process.read(connection);

    assert!(
        response.starts_with("HTTP/1.1 408 REQUEST TIMEOUT"),
        "{response}"
    );

    assert!(
        response.contains("<p>Sorry, I did not receive your request in time.</p>"),
        "{response}"
    );
}

#[test]
fn oversized_header_returns_400_page() {
    let server_process = start_server();

    let big_value = "d".repeat(10 * 1024);
    let request = format!("GET / HTTP/1.1\r\nX-Big: {big_value}\r\n\r\n");

    let connection = server_process.send(&request);
    let response = server_process.read(connection);

    assert!(
        response.starts_with("HTTP/1.1 400 BAD REQUEST"),
        "{response}"
    );
    assert!(
        response.contains("<p>Sorry, I can't read your request.</p>"),
        "{response}"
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
fn shutdown_abandons_in_flight_sleep_request() {
    let mut server_process = start_server();

    let _slow_response = server_process.send("GET /sleep HTTP/1.1\r\n\r\n");
    // Send a fast request to confirm the sleep request was received
    let fast_response = server_process.get("/");
    assert!(
        fast_response.starts_with("HTTP/1.1 200 OK"),
        "{fast_response}"
    );

    server_process.write_stdin("q\n");
    // set to 3 seconds as the shutdown is limited to 2 seconds and the sleep request takes 5 seconds
    let status = server_process.wait_for_exit(Duration::from_secs(3));
    assert_eq!(status.code(), Some(1), "{status}");

    let stderr_output = server_process.read_stderr();
    assert!(
        stderr_output.contains("timed out; job abandoned"),
        "{stderr_output}"
    );
}

#[test]
fn post_echo_returns_request_body() {
    let server_process = start_server();

    let body = r#"{"name":"Dave"}"#;
    let response = server_process.post("/echo", "localhost", body);

    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(response.contains(body), "{response}");
}
