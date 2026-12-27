#pragma once
#include <stdbool.h>
#include <stdint.h>

// Functions of crates/oc-ffi-testing: the real core on the fake engine, in a folder of its own.
// Each returns NULL, or an error that opencross_testing_free takes back.

typedef struct OpenCrossHome OpenCrossHome;

void opencross_testing_free(char *_Nullable error);
char *_Nullable opencross_testing_home(const char *_Nonnull programs, OpenCrossHome *_Nullable *_Nonnull home);
const char *_Nonnull opencross_testing_path(const OpenCrossHome *_Nonnull home);
char *_Nullable opencross_testing_end(OpenCrossHome *_Nonnull home);
char *_Nullable opencross_testing_core(const OpenCrossHome *_Nonnull home, uint64_t sink, uint64_t *_Nonnull core);
char *_Nullable opencross_testing_fill_bottles(const OpenCrossHome *_Nonnull home, uint32_t bottles, uint32_t programs);
char *_Nullable opencross_testing_program(const char *_Nonnull path, const char *_Nonnull behaviour, bool windows);
// The core on the real engine, in the folder that OPENCROSS_HOME names. `programs` holds the helper, the launcher stub and the
// Windows runner. What it opens stays behind the other windows.
char *_Nullable opencross_testing_real_core(const char *_Nonnull programs, uint64_t sink, uint64_t *_Nonnull core);
