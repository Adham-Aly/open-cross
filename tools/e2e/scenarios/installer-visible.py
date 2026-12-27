"""Installers that show their windows: unknown ones always, others when the user wants it."""
OPENS_WINDOWS = True


def scenario(t):
    t.set_up()

    unknown = t.fixtures.setup(auto=500)
    offer = t.ocx("inspect", unknown.path)
    t.equal((offer["action"], offer["silent"]), ("install", False), "offer for an unknown installer")
    receipt = t.receipt(t.install(unknown))
    t.equal(receipt["silent"], False, "an unknown installer ran silently")
    t.check("family" not in receipt, f"an unknown installer has a family: {receipt}")

    known = t.fixtures.setup("nsis", auto=500)
    t.equal(t.ocx("inspect", known.path)["silent"], True, "silent offer for a known installer")
    receipt = t.receipt(t.install(known, "--show"))
    t.equal((receipt["family"], receipt["silent"]), ("nsis", False), "receipt of an installer that was shown")
    t.nothing_left_of_jobs()
