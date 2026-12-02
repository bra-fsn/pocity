# Pocket City — isometric Earth. Everything runs in Docker.
#   make            build the image and serve http://localhost:8091
#   make down       stop the server
#   PORT=8090 make  serve on another host port

PORT ?= 8091
export PORT

COMPOSE := docker compose

.DEFAULT_GOAL := up

.PHONY: up down build logs restart

up:
	@echo "Pocket City → http://localhost:$(PORT)"
	$(COMPOSE) up --build

build:
	$(COMPOSE) build

down:
	$(COMPOSE) down

logs:
	$(COMPOSE) logs -f --tail=200

restart: down up
