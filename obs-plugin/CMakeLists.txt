# SPDX-License-Identifier: GPL-2.0-or-later
# Copyright (C) 2026 Holy Crop contributors
cmake_minimum_required(VERSION 3.28)

project(holycrop-source VERSION 0.1.0 LANGUAGES C CXX)

# Optional companion to the Holy Crop desktop app: an OBS input source that reads the
# shared-memory frame ring Holy Crop publishes (`holycrop-cli run --shm` or the app's
# "OBS Plugin" output). Most users never need it — Syphon (macOS), Spout2 (Windows),
# v4l2loopback (Linux) or the local SRT stream work with stock OBS.
#
# Build against an OBS Studio development tree or SDK:
#   cmake -S obs-plugin -B build/obs-plugin -DCMAKE_PREFIX_PATH=/path/to/obs-studio/build
#   cmake --build build/obs-plugin --config Release

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

find_package(libobs REQUIRED)

add_library(holycrop-source MODULE src/holycrop-source.cpp src/shm-reader.cpp)
target_include_directories(holycrop-source PRIVATE include)
target_link_libraries(holycrop-source PRIVATE OBS::libobs)
set_target_properties(holycrop-source PROPERTIES PREFIX "")

if(APPLE)
  set_target_properties(holycrop-source PROPERTIES BUNDLE ON BUNDLE_EXTENSION plugin)
elseif(UNIX)
  target_link_libraries(holycrop-source PRIVATE rt)
endif()

install(TARGETS holycrop-source LIBRARY DESTINATION obs-plugins BUNDLE DESTINATION obs-plugins)
install(DIRECTORY data/ DESTINATION data/obs-plugins/holycrop-source)
