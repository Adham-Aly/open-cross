"""SuperTuxKart: the zip with programs for four processors; first questions, driving, quitting, opening again."""
import _real as real

OPENS_WINDOWS = True
ENGINES = ("real",)

TITLE = "SuperTuxKart"
RED, GREEN, SKY, STOP = "ff4949", "50960a", "3370cb", "b91313"


def scenario(t):
    t.set_up()
    program = real.install(t, "SuperTuxKart-1.5-win.zip")
    real.check_entry(t, program, "SuperTuxKart", r"build-x86_64\bin\supertuxkart.exe")
    real.no_links(t, program)

    real.open_it(t, program)
    connect = (f"until:365,520,{RED}", "wait:500", "click:365,575")  # "No"
    name = (f"until:414,645,{RED}", "wait:500", "click:609,660")
    player = (f"until:857,640,{GREEN}", "wait:500", "click:857,657")
    tutorial = (f"until:613,485,{GREEN}", "wait:500", "click:613,517")
    drive = (f"until:300,60,{SKY}", "wait:3000", "hold:up,1500")
    real.play(t, program, TITLE, *connect, *name, *player, *tutorial, *drive)
    real.picture(t, program, TITLE, "supertuxkart")
    real.check_running(t, program, TITLE)

    leave = ("size:1290,760", "key:escape", f"until:247,425,{STOP}", "wait:500", "click:247,463")
    real.play(t, program, TITLE, *leave, f"until:1246,680,{STOP}", "wait:500", "click:1246,692")
    real.quits(t, program)

    # It knows the player and its window, and asks nothing any more.
    real.open_it(t, program)
    real.play(t, program, TITLE, f"until:1246,680,{STOP}", "wait:500", "click:1246,692")
    real.quits(t, program)
