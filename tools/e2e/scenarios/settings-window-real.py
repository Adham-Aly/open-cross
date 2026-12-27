"""The settings of a program that only show with a window: Apple's OpenGL, the performance overlay, high resolution."""
from _probes import Probes, change, run

OPENS_WINDOWS = True
ENGINES = ("real",)


def scenario(t):
    t.set_up()
    probes = Probes(t)
    opengl_and_overlay(t, probes)
    high_resolution(t, probes)


def opengl_and_overlay(t, probes):
    program = probes.install("present-x64", "gl", windows=True)
    run(t, program).has(t, "zink")
    change(t, program, "apple_opengl=true")
    log = run(t, program)
    log.has_not(t, "zink")
    t.equal(log.choices("present-x64.exe")["opengl"], "cgl", "opengl")
    change(t, program, "apple_opengl=false", "arguments=11")
    run(t, program).has_not(t, "[libMTLHud]")
    change(t, program, "performance_overlay=true")
    run(t, program).has(t, "[libMTLHud]")


def high_resolution(t, probes):
    aware = probes.install("dpi-aware-x64", windows=True)
    plain = probes.install("scale-x86", windows=True)
    run(t, aware).has(t, "window dpi 96")
    for program in (aware, plain):
        change(t, program, "high_resolution=true")
    run(t, aware).has(t, "window dpi 192")
    run(t, plain).has(t, "system dpi 96")  # the engine enlarges what does not handle scaling
    change(t, aware, "high_resolution=false")
    run(t, aware).has(t, "window dpi 96")
