#!/bin/bash

# Create the output directory if it doesn't exist
mkdir -p ./llm_summaries/

# Look for Cargo.toml exactly one directory deep (flat workspace structure)
for cargo_file in */Cargo.toml; do
    # Ensure the glob actually resolved to an existing file
    [ -f "$cargo_file" ] || continue

    # Extract the directory (crate) name
    CRATE_DIR=$(dirname "$cargo_file")
    NAME=$(basename "$CRATE_DIR")

    # Define the output file path
    OUT_FILE="./llm_summaries/${NAME}.rs"

    # Initialize/clear the output file
    > "$OUT_FILE"

    # --- 1. Append Cargo.toml block ---
    echo "// ./$CRATE_DIR/Cargo.toml" >> "$OUT_FILE"
    echo "/*" >> "$OUT_FILE"
    cat "$cargo_file" >> "$OUT_FILE"
    echo "" >> "$OUT_FILE"
    echo "" >> "$OUT_FILE"
    echo "*/" >> "$OUT_FILE"

    # --- 2. Append all .rs files ---
    # Find all Rust files in the crate, sort them for consistent ordering,
    # and append their contents with the specified comment headers and spacing.
    find "./$CRATE_DIR" -type f -name "*.rs" | sort | while IFS= read -r rs_file; do
        echo "// $rs_file" >> "$OUT_FILE"
        cat "$rs_file" >> "$OUT_FILE"
        echo "" >> "$OUT_FILE"
        echo "" >> "$OUT_FILE"
    done

    echo "Successfully generated summary for crate: $NAME -> $OUT_FILE"
done

echo "Done!"
