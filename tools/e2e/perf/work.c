/* The same small pieces of work as a Windows program and as a Mac program, to see what the engine costs.
 *
 *   work nbody <steps>          moves five planets: arithmetic with double precision, one number at a time
 *   work vectors <rounds>       turns and normalises vectors as a game does: single precision, several at a time
 *   work files <folder>         writes, reads and deletes files in an empty folder
 *   work starts <count>         starts itself that many times, each after the last has ended
 *   work nothing                ends at once
 *
 * Prints lines of a name, milliseconds and a number that shows that the work was really done.
 */
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* ---- the two systems ---- */

static _Noreturn void fail(const char *what)
{
    fprintf(stderr, "failed: %s\n", what);
    exit(1);
}

#ifdef _WIN32
#include <windows.h>

typedef HANDLE File;
#define SEPARATOR "\\"

static double now(void)
{
    LARGE_INTEGER ticks, a_second;
    QueryPerformanceCounter(&ticks);
    QueryPerformanceFrequency(&a_second);
    return 1000.0 * ticks.QuadPart / a_second.QuadPart;
}

static File create(const char *path)
{
    File file = CreateFileA(path, GENERIC_WRITE, 0, NULL, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, NULL);
    if (file == INVALID_HANDLE_VALUE) fail(path);
    return file;
}

static File open_file(const char *path)
{
    File file = CreateFileA(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    if (file == INVALID_HANDLE_VALUE) fail(path);
    return file;
}

static void put(File file, const void *data, unsigned size)
{
    DWORD done;
    if (!WriteFile(file, data, size, &done, NULL) || done != size) fail("write");
}

static void get(File file, void *data, unsigned size, unsigned long long from)
{
    OVERLAPPED place = {.Offset = (DWORD)from, .OffsetHigh = (DWORD)(from >> 32)};
    DWORD done;
    if (!ReadFile(file, data, size, &done, &place) || done != size) fail("read");
}

static void close_file(File file) { CloseHandle(file); }

static void delete_file(const char *path)
{
    if (!DeleteFileA(path)) fail(path);
}

static void start_and_wait(void)
{
    char own[MAX_PATH], line[] = "work nothing";
    STARTUPINFOA how = {.cb = sizeof(how)};
    PROCESS_INFORMATION started;
    GetModuleFileNameA(NULL, own, sizeof(own));
    if (!CreateProcessA(own, line, NULL, NULL, FALSE, 0, NULL, NULL, &how, &started)) fail(own);
    WaitForSingleObject(started.hProcess, INFINITE);
    CloseHandle(started.hThread);
    CloseHandle(started.hProcess);
}

#else
#include <fcntl.h>
#include <mach-o/dyld.h>
#include <spawn.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

typedef int File;
#define SEPARATOR "/"

static double now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }

static File create(const char *path)
{
    File file = open(path, O_WRONLY | O_CREAT | O_EXCL, 0644);
    if (file < 0) fail(path);
    return file;
}

static File open_file(const char *path)
{
    File file = open(path, O_RDONLY);
    if (file < 0) fail(path);
    return file;
}

static void put(File file, const void *data, unsigned size)
{
    if (write(file, data, size) != (ssize_t)size) fail("write");
}

static void get(File file, void *data, unsigned size, unsigned long long from)
{
    if (pread(file, data, size, (off_t)from) != (ssize_t)size) fail("read");
}

static void close_file(File file) { close(file); }

static void delete_file(const char *path)
{
    if (unlink(path)) fail(path);
}

static void start_and_wait(void)
{
    char own[4096], *line[] = {"work", "nothing", NULL};
    uint32_t size = sizeof(own);
    pid_t started;
    int end;
    if (_NSGetExecutablePath(own, &size) || posix_spawn(&started, own, NULL, NULL, line, NULL)) fail("spawn");
    if (waitpid(started, &end, 0) != started || end) fail("wait");
}
#endif

static void report(const char *name, double began, double check)
{
    printf("%s %.3f %.9g\n", name, now() - began, check);
    fflush(stdout);
}

/* ---- arithmetic ---- */

struct body { double x, y, z, vx, vy, vz, mass; };

static double energy(const struct body *b, int count)
{
    double e = 0;
    for (int i = 0; i < count; i++) {
        e += 0.5 * b[i].mass * (b[i].vx * b[i].vx + b[i].vy * b[i].vy + b[i].vz * b[i].vz);
        for (int j = i + 1; j < count; j++) {
            double x = b[i].x - b[j].x, y = b[i].y - b[j].y, z = b[i].z - b[j].z;
            e -= b[i].mass * b[j].mass / sqrt(x * x + y * y + z * z);
        }
    }
    return e;
}

static void nbody(int steps)
{
    /* A heavy sun and four planets, in made-up units. */
    struct body b[5] = {
        {0, 0, 0, 0, 0, 0, 40}, {5, 0, 0.1, 0, 2.8, 0, 0.04}, {0, 9, -0.4, -2.1, 0, 0.1, 0.01},
        {-15, 0, 0.3, 0, -1.6, 0, 0.002}, {0, -25, 0.2, 1.2, 0, 0, 0.002},
    };
    double began = now(), step = 0.001;
    while (steps--) {
        for (int i = 0; i < 5; i++)
            for (int j = i + 1; j < 5; j++) {
                double x = b[i].x - b[j].x, y = b[i].y - b[j].y, z = b[i].z - b[j].z;
                double square = x * x + y * y + z * z, force = step / (square * sqrt(square));
                b[i].vx -= x * b[j].mass * force, b[i].vy -= y * b[j].mass * force, b[i].vz -= z * b[j].mass * force;
                b[j].vx += x * b[i].mass * force, b[j].vy += y * b[i].mass * force, b[j].vz += z * b[i].mass * force;
            }
        for (int i = 0; i < 5; i++) b[i].x += step * b[i].vx, b[i].y += step * b[i].vy, b[i].z += step * b[i].vz;
    }
    report("nbody", began, energy(b, 5));
}

#define VECTORS 4096

static void vectors(int rounds)
{
    static float x[VECTORS], y[VECTORS], z[VECTORS];
    const float turn[9] = {0.8f, -0.6f, 0, 0.6f, 0.8f, 0, 0, 0, 1}; /* about one axis, by no round part of a circle */
    double began, sum = 0;
    for (int i = 0; i < VECTORS; i++) x[i] = i % 17 + 1, y[i] = i % 5 - 2, z[i] = i % 11 - 5;
    began = now();
    while (rounds--)
        for (int i = 0; i < VECTORS; i++) {
            float a = turn[0] * x[i] + turn[1] * y[i] + turn[2] * z[i];
            float b = turn[3] * x[i] + turn[4] * y[i] + turn[5] * z[i];
            float c = turn[6] * x[i] + turn[7] * y[i] + turn[8] * z[i];
            float shorter = 1.0f / sqrtf(a * a + b * b + c * c);
            x[i] = a * shorter, y[i] = b * shorter, z[i] = c * shorter;
        }
    for (int i = 0; i < VECTORS; i++) sum += x[i] * x[i] + y[i] * y[i] + z[i] * z[i];
    report("vectors", began, sum);
}

/* ---- files ---- */

#define PART (1 << 20)
#define PARTS 512
#define SMALL 4096
#define PIECES 100000
#define COUNT 2000

static void files(const char *folder)
{
    static unsigned char data[PART];
    char path[1024];
    double began;
    unsigned long long sum = 0;
    unsigned random = 1;
    File file;

    for (int i = 0; i < PART; i++) data[i] = (unsigned char)(i * 7 + i / 251);
    snprintf(path, sizeof(path), "%s" SEPARATOR "big", folder);

    began = now();
    file = create(path);
    for (int i = 0; i < PARTS; i++) put(file, data, PART);
    close_file(file);
    report("write-big", began, PARTS);

    began = now();
    file = open_file(path);
    for (int i = 0; i < PARTS; i++) {
        get(file, data, PART, (unsigned long long)i * PART);
        sum += data[i];
    }
    report("read-big", began, sum);

    began = now();
    for (int i = 0; i < PIECES; i++) {
        random = random * 1103515245u + 12345u;
        get(file, data, SMALL, (unsigned long long)(random >> 8) % (PARTS * (PART / SMALL)) * SMALL);
        sum += data[5];
    }
    close_file(file);
    report("read-pieces", began, sum);
    delete_file(path);

    began = now();
    for (int i = 0; i < COUNT; i++) {
        snprintf(path, sizeof(path), "%s" SEPARATOR "small-%d", folder, i);
        file = create(path);
        put(file, data, SMALL);
        close_file(file);
    }
    report("create-small", began, COUNT);

    began = now();
    for (int i = 0; i < COUNT; i++) {
        snprintf(path, sizeof(path), "%s" SEPARATOR "small-%d", folder, i);
        file = open_file(path);
        get(file, data, SMALL, 0);
        close_file(file);
        sum += data[7];
    }
    report("open-small", began, sum);

    began = now();
    for (int i = 0; i < COUNT; i++) {
        snprintf(path, sizeof(path), "%s" SEPARATOR "small-%d", folder, i);
        delete_file(path);
    }
    report("delete-small", began, COUNT);
}

static void starts(int count)
{
    double began = now();
    for (int i = 0; i < count; i++) start_and_wait();
    report("starts", began, count);
}

int main(int count, char **words)
{
    const char *what = count > 1 ? words[1] : "", *with = count > 2 ? words[2] : NULL;
    if (!strcmp(what, "nothing")) return 0;
    if (with && !strcmp(what, "nbody")) return nbody(atoi(with)), 0;
    if (with && !strcmp(what, "vectors")) return vectors(atoi(with)), 0;
    if (with && !strcmp(what, "files")) return files(with), 0;
    if (with && !strcmp(what, "starts")) return starts(atoi(with)), 0;
    fail("no such work");
}
