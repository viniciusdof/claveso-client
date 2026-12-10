[windows]
set shell := ["bash", "-cu"]
set working-directory := '..'

# Start ../claveso-server in the background for manual live checks, waiting until it is ready.
[default]
start:
    pitchfork start server

# Stop every background service of this project.
stop:
    pitchfork stop --local

# Follow the local server logs.
logs:
    pitchfork logs server --tail
