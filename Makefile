push:
	podman build -t registry.georgefox.edu/johnk/lorekeeper . 
	podman push registry.georgefox.edu/johnk/lorekeeper:latest

