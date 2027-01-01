cmake_minimum_required(VERSION 3.20)
project(xbox360_libretro LANGUAGES C RC)

if(NOT WIN32 OR NOT CMAKE_SIZEOF_VOID_P EQUAL 8)
  message(FATAL_ERROR "O núcleo requer Windows x64.")
endif()

set(XENIA_LR_EXE "" CACHE FILEPATH "Executável xenia_lr.exe a ser incorporado")
set(LIBRETRO_INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../xbox-libretro/deps/libretro-common/include"
    CACHE PATH "Diretório que contém libretro.h")
if(NOT EXISTS "${XENIA_LR_EXE}")
  message(FATAL_ERROR "Compile o alvo xenia-lr e informe o caminho em XENIA_LR_EXE.")
endif()
if(NOT EXISTS "${LIBRETRO_INCLUDE_DIR}/libretro.h")
  message(FATAL_ERROR "Informe o diretório de libretro.h em LIBRETRO_INCLUDE_DIR.")
endif()

file(TO_CMAKE_PATH "${XENIA_LR_EXE}" XENIA_RESOURCE_PATH)
configure_file(src/xbox360_libretro.rc.in xbox360_libretro.rc @ONLY)
set_source_files_properties("${CMAKE_CURRENT_BINARY_DIR}/xbox360_libretro.rc"
    PROPERTIES OBJECT_DEPENDS "${XENIA_LR_EXE}")

add_library(xbox360_libretro SHARED src/xbox360_libretro.c
    "${CMAKE_CURRENT_BINARY_DIR}/xbox360_libretro.rc")
target_include_directories(xbox360_libretro PRIVATE "${LIBRETRO_INCLUDE_DIR}" edge/src)
set_target_properties(xbox360_libretro PROPERTIES PREFIX "" C_STANDARD 17 C_STANDARD_REQUIRED ON)

get_filename_component(XENIA_BUILD_DIR "${XENIA_LR_EXE}/../../.." ABSOLUTE)
if(EXISTS "${XENIA_BUILD_DIR}/version.h")
  file(STRINGS "${XENIA_BUILD_DIR}/version.h" VERSION_LINE REGEX "^#define XE_BUILD_COMMIT_SHORT ")
  if(VERSION_LINE MATCHES [=["([a-f0-9]+)"]=])
    target_compile_definitions(xbox360_libretro PRIVATE CORE_VERSION="edge-${CMAKE_MATCH_1}-lr1")
  endif()
endif()

add_executable(lrtest test/lrtest.c)
target_include_directories(lrtest PRIVATE "${LIBRETRO_INCLUDE_DIR}")
target_link_libraries(lrtest PRIVATE winmm)
set_target_properties(lrtest PROPERTIES C_STANDARD 17 C_STANDARD_REQUIRED ON)

if(MSVC)
  set_property(TARGET xbox360_libretro lrtest PROPERTY MSVC_RUNTIME_LIBRARY "MultiThreaded")
  target_compile_options(xbox360_libretro PRIVATE /utf-8)
endif()
