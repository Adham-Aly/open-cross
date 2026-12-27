"""A game whose window stays empty is opened with other graphics by itself, and the person hears of it once."""

ENGINES = ("fake",)  # a real program that draws nothing on one set only would say something about that set, not about us
OPENS_WINDOWS = True


def scenario(t):
    t.set_up()
    program = t.install(t.fixtures.empty_on("dxmt"))
    before = t.entry(program)["settings"]
    t.open(program)
    t.wait_for("other graphics", lambda: len(t.sessions(program)) == 2, 60 + t.patience)
    first, second = t.sessions(program)
    t.equal((first["outcome"], first["start"]["failure"]["cause"]["type"]), ("crashed", "shows-nothing"), "the first start")
    t.equal(second["start"]["opening"], first["start"]["opening"], "the opening")
    t.wait_for("them to be kept", lambda: t.entry(program)["settings"] != before, t.patience)
    t.equal(t.problem(program), None, "the problem in the library")
    news = t.program(program["id"])["news"]
    t.check(news and "graphics" in news, f"the news: {news}")
    t.ocx("stop", program["id"])
