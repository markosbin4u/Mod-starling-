# Private Video Vault

Run `python3 tools/video-vault/serve.py` on the computer that will open the vault. Set a unique password at the hidden terminal prompt, then open `http://127.0.0.1:8770` and log in as `owner`. The server listens on loopback only and does not serve the repository. Do not host the folder with a static server: that bypasses authentication. For remote use, put the local service behind an HTTPS reverse proxy with access restrictions and rate limiting; do not expose Basic authentication over plain HTTP.

The library is browser-local, not encrypted by the login password. Keep the same browser profile, host and port; moving between origins does not move saved data. For privacy from other people using the same device, use a separate OS account or browser profile. HTTP Basic logout is browser-managed; close the private browser session to clear its login, but note that private browsing can also discard library storage.

The automatic Pornhub thumbnail lookup reads public Open Graph metadata from the canonical video page, sends only the video ID, and does not follow redirects, use cookies, or bypass restrictions. If metadata or remote image loading is unavailable, enter the thumbnail URL manually. The thumbnail itself is loaded in the browser from its source. The site does not download videos.

The password is set each time the server starts and is not saved. Restart to choose a new one without wiping the browser library. Short passwords are accepted for local use; use a strong password if configuring remote access.
