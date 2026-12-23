# zoporter в контейнере: статический musl-бинарь на scratch (бинарь <600 КБ, образ ~1 МБ).
# Бинарь подготавливается рядом с Dockerfile (см. tools/make-image.sh):
#   cargo build --release --target <triple>
#   cp target/<triple>/release/zoporter deploy/docker/zoporter
#   docker build -t zoporter:0.6.0 deploy/docker/
FROM scratch
COPY zoporter /zoporter
EXPOSE 5500
ENTRYPOINT ["/zoporter"]
CMD ["--listen", "0.0.0.0:5500"]
