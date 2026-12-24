cmake_minimum_required(VERSION 3.18)
project(mcsa_files LANGUAGES C)

add_library(mcsa_files SHARED mcsa_files.c)
target_link_options(mcsa_files PRIVATE "-Wl,-z,max-page-size=16384")
