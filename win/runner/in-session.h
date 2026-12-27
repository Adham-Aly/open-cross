/* What oc-runner.exe does in the session of a program that runs already. Both return the exit code. */
#ifndef IN_SESSION_H
#define IN_SESSION_H

enum { EXIT_DONE = 0, EXIT_STAYS = 3, EXIT_NOTHING_TO_DO = 4 };

int to_window(void);
int let_go(void);

#endif
