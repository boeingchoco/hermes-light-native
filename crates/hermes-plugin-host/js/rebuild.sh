#!/bin/sh
# Run npm ci --ignore-scripts here once before regenerating.
set -eu
cd "$(dirname "$0")"
node_modules/.bin/esbuild render.js --bundle --format=iife --platform=neutral \
    --main-fields=module,main --conditions=browser --define:process.env.NODE_ENV='"production"' \
    --minify --target=es2022 --outfile=bundle.js
sha256sum bundle.js | cut -d' ' -f1 > bundle.sha256
