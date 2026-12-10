[windows]
set shell := ["bash", "-cu"]
set working-directory := '..'

# List dev targets.
[default]
[private]
help:
    @{{ just_executable() }} --list dev

# Start ../claveso-server in the background for manual live checks, waiting until it is ready.
start:
    pitchfork start server

# Stop every background service of this project.
stop:
    pitchfork stop --local

# Follow the local server logs.
logs:
    pitchfork logs server --tail
