# The release binary and nothing else, for platforms that run images (App Platform).
# No build steps: `make image` builds the binary first (make release) and only packages it.
# distroless/static: CA certificates, /etc/passwd with a nonroot user, no shell.
FROM gcr.io/distroless/static-debian12:nonroot
COPY intf /intf
ENV APP_ENV=production
ENTRYPOINT ["/intf"]
CMD ["serve"]
