# Developer shortcuts for rok

# Run the project with current directory as default
run:
    cargo run -- .

# Run all tests
test:
    cargo test

# Run code quality checks
lint:
    cargo clippy && cargo fmt --check

# Build the final optimized release binary
build-release:
    cargo build --release
    @echo "Release build complete. Binary located at target/release/rok"
    @ls -lh target/release/rok

# Benchmarking
bench:
    cargo bench

# Install the binary to ~/.cargo/bin
install: build-release
    @mkdir -p ~/.cargo/bin
    @cp target/release/rok ~/.cargo/bin/rok
    @echo "rok installed successfully to ~/.cargo/bin/rok"
