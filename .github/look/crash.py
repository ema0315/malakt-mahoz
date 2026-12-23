import glob, json, os
for path in sorted(glob.glob(os.path.expanduser("~/Library/Logs/DiagnosticReports/Malakt*.ips")))[-1:]:
    data = json.loads(open(path).read().split("\n", 1)[1])
    print(data.get("exception"), data.get("termination"), data.get("asi"))
    images = data["usedImages"]
    for thread in data["threads"]:
        if thread.get("triggered"):
            for frame in thread["frames"][:90]:
                print(images[frame["imageIndex"]].get("name"), frame.get("symbol"), frame.get("imageOffset"), frame.get("sourceFile"), frame.get("sourceLine"))
