# The image of a test project for `check_e2e`: whatever local image the test is given as its base, and root as
# the user (the check runs it as 65532 all the same). It holds no code of the project: the project is the
# archive the check unpacks into /src.
# No parser directive stands at the top of this file, on purpose: the one that names a syntax makes BuildKit pull
# a frontend image, and nothing here may be pulled.
ARG BASE
FROM ${BASE}
USER root
LABEL app.hornhoof.e2e="check-project"
