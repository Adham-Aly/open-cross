/* A library with one function; with -DNEEDS it needs `probe` from another library itself. */
#ifdef NEEDS
__declspec(dllimport) int probe(void);
__declspec(dllexport) int probe2(void) { return probe(); }
#else
__declspec(dllexport) int probe(void) { return 7; }
#endif
