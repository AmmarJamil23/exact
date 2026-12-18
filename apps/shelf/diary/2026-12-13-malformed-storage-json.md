surfaces: shared app storage
agent: Devin
task: preserve saved data when JSON decoding fails

### Rough
An empty library file was also treated as missing, before parsing.
Only a missing file now seeds the library.

### Lean in
The app answers can be tested with in-memory storage that records any
replacement of the damaged file.

### Needed
- files: provided

### Checkpoints
- editing app.ts: all five app regression tests fail before the fix and pass with it.
