# --- Build stage ---
    FROM rust:1.98-slim AS builder

    WORKDIR /app
    
    # Install build dependencies (adjust if your crates need more, e.g. libssl-dev, pkg-config)
    RUN apt-get update && apt-get install -y pkg-config libssl-dev && rm -rf /var/lib/apt/lists/*
    
    COPY Cargo.toml Cargo.lock ./
    COPY src ./src
    
    RUN cargo build --release
    
    # --- Runtime stage ---
    FROM debian:bookworm-slim
    
    WORKDIR /app
    
    RUN apt-get update && apt-get install -y ca-certificates libssl3 && rm -rf /var/lib/apt/lists/*
    
    # Adjust the binary name below to match your Cargo.toml [package] name
    COPY --from=builder /app/target/release/stock-bot ./app
    
    # Koyeb sets $PORT; your app should bind to 0.0.0.0:$PORT
    ENV PORT=3000
    EXPOSE 3000
    
    CMD ["./app"]