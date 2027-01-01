"""Private REST exercise invoked from live_api on a throwaway project."""


def exercise(query, send_cmd):
    revision = query("get_state")["revision"]
    before = query("get_project")
    plan = query("rename_project", id="active", name="Evening", preview=True, expectedRevision=revision)
    assert plan["preview"] and not plan["applied"] and plan["revision"] == revision
    assert query("get_project") == before
    changed = query("rename_project", id="active", name="Rehearsal", expectedRevision=revision)
    assert changed["applied"] and changed["revision"] != revision
    send_cmd("rename_project", 400, id="active", name="Stale", expectedRevision=revision)
    assert query("get_project")["name"] == "Rehearsal"

    send_cmd("create_show", name="Welcome desk", text="[Start]\nDoors open at noon", expectedRevision=changed["revision"])
    project = query("get_project")
    assert len(project["shows"]) == len(before["shows"]) + 1
    key = project["shows"][-1]["id"]
    plain = query("get_plain_text", id=key)["value"]
    assert "Doors open at noon" in plain
    send_cmd("set_plain_text", id=key, value=plain.replace("noon", "ten"))
    assert "Doors open at ten" in query("get_plain_text", id=key)["value"]
    send_cmd("set_show", id=key, value={"name":"Welcome team"})
    assert query("get_show", id=key)["name"] == "Welcome team"
    send_cmd("set_show", 400, id=key, value={"media":{}})
    send_cmd("set_plain_text", 400, id=key, value=plain, expectedRevision=revision)
    assert query("get_project")["shows"][-1]["name"] == "Welcome team"

    dry = query("add_to_project", projectId="active", id=key, preview=True)
    assert dry["count"] == len(project["shows"]) + 1 and not dry["applied"]
    added = query("add_to_project", projectId="active", id=key, expectedRevision=dry["revision"])
    assert added["applied"] and added["showId"] != key
    last = added["index"]
    send_cmd("remove_project_item", 400, id="active", index=last, expectedShowId=key)
    assert query("get_project")["shows"][-1]["id"] == added["showId"]
    query("remove_project_item", id="active", index=last, expectedShowId=added["showId"])
    query("remove_project_item", id="active", index=last-1, expectedShowId=key)
    query("rename_project", id="active", name=before["name"])
    assert query("get_project") == before
    print("Project preview, stale writes, native text editing, row guards and restoration passed", flush=True)
