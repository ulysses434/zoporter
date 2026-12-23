# zoporter в контейнере: статический musl-бинарь на scratch (~450 КБ образ).
# Бинарь подготавливается рядом с Dockerfile (см. tools/make-image.sh):
#   cargo build --release --target <triple>
#   cp target/<triple>/release/zoporter deploy/docker/zoporter
#   docker build -t zoporter:0.5.0 deploy/docker/
FROM scratch
COPY zoporter /zoporter
EXPOSE 5500
ENTRYPOINT ["/zoporter"]
CMD ["--listen", "0.0.0.0:5500"]
