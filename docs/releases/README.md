# Release notes source

Before pushing a `vX.Y.Z` tag, add `vX.Y.Z.md` in this directory. The release workflow rejects a missing file or wrong section order. Use concise English first, one `---` separator, then Chinese:

```markdown
# Disk Geek X X.Y.Z

## English

- Changes and fixes.

---

## 中文

- 变更与修复。
```

The exact file is embedded in `latest.json` and uploaded to the GitHub Release. Pushing a matching version tag runs tests/build and validates the exact EXE on the dedicated standard-user Windows 10 runner. Only then does the publish job create a draft, compare the uploaded assets byte for byte, and publish. Manual runs on main are rehearsals only.
