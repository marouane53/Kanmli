# Kanmli for Fcitx5. Build: cmake -S linux -B build/linux && cmake --build build/linux
cmake_minimum_required(VERSION 3.19)
project(kanmli-fcitx5 VERSION 0.4.2 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

# 5.1.12 is the first version with FCITX_ADDON_FACTORY_V2.
find_package(Fcitx5Core 5.1.12 REQUIRED)
find_package(Fcitx5Utils REQUIRED)
find_package(Fcitx5Config REQUIRED)
include(GNUInstallDirs)

get_filename_component(ROOT "${CMAKE_CURRENT_SOURCE_DIR}/.." ABSOLUTE)

# --- The Rust core ---
# cargo runs in core/, so that rustup reads core/rust-toolchain.toml. The host triple is explicit,
# so that a build.target in a Cargo config cannot move the archive.
find_program(CARGO cargo REQUIRED)
find_program(RUSTC rustc REQUIRED)
execute_process(COMMAND ${RUSTC} -vV WORKING_DIRECTORY "${ROOT}/core"
                OUTPUT_VARIABLE RUSTC_INFO OUTPUT_STRIP_TRAILING_WHITESPACE COMMAND_ERROR_IS_FATAL ANY)
string(REGEX MATCH "host: ([^\n]+)" _ "${RUSTC_INFO}")
set(RUST_HOST "${CMAKE_MATCH_1}")
set(RUST_TARGET_DIR "${CMAKE_BINARY_DIR}/rust")
set(RUST_LIB "${RUST_TARGET_DIR}/${RUST_HOST}/release/libkanmli_core.a")
set(CARGO_CMD ${CMAKE_COMMAND} -E env CARGO_TARGET_DIR=${RUST_TARGET_DIR} ${CARGO})

# The system libraries that the Rust archive needs, as reported by rustc. This also builds the archive.
execute_process(COMMAND ${CARGO_CMD} rustc --release --locked --color never --target ${RUST_HOST} --lib
                        -- --print native-static-libs
                WORKING_DIRECTORY "${ROOT}/core" ERROR_VARIABLE RUSTC_LOG RESULT_VARIABLE RUSTC_RESULT)
if(NOT RUSTC_RESULT EQUAL 0)
  message(FATAL_ERROR "cargo rustc failed:\n${RUSTC_LOG}")
endif()
string(REGEX MATCH "native-static-libs: ([^\n]+)" _ "${RUSTC_LOG}")
separate_arguments(RUST_NATIVE_LIBS UNIX_COMMAND "${CMAKE_MATCH_1}")
if(NOT RUST_NATIVE_LIBS)
  message(FATAL_ERROR "rustc gave no native library list:\n${RUSTC_LOG}")
endif()

# Each build checks the sources of the core again (cargo skips the work when nothing changed).
# The command is the one above, so cargo sees the same build and does not compile it twice.
add_custom_target(kanmli_core_build ALL
  COMMAND ${CARGO_CMD} rustc --release --locked --color never --target ${RUST_HOST} --lib
          -- --print native-static-libs
  WORKING_DIRECTORY "${ROOT}/core" BYPRODUCTS "${RUST_LIB}" USES_TERMINAL)
add_library(kanmli_core STATIC IMPORTED)
set_target_properties(kanmli_core PROPERTIES IMPORTED_LOCATION "${RUST_LIB}"
                      INTERFACE_LINK_LIBRARIES "${RUST_NATIVE_LIBS}")
add_dependencies(kanmli_core kanmli_core_build)

# --- The addon ---
# The model and the word list are installed here; $KANMLI_DATA overrides it.
set(KANMLI_DATA_DIR "${CMAKE_INSTALL_FULL_DATADIR}/kanmli")

add_library(kanmli_lib STATIC src/core.cpp src/composer.cpp)
target_include_directories(kanmli_lib PUBLIC src "${ROOT}/core/include")
target_compile_definitions(kanmli_lib PUBLIC KANMLI_DATA_DIR="${KANMLI_DATA_DIR}")
target_compile_options(kanmli_lib PRIVATE -Wall -Wextra)
target_link_libraries(kanmli_lib PUBLIC Fcitx5::Core Fcitx5::Config Fcitx5::Utils kanmli_core)

add_library(kanmli MODULE src/engine.cpp)
target_link_libraries(kanmli PRIVATE kanmli_lib)
target_compile_options(kanmli PRIVATE -Wall -Wextra)
set_target_properties(kanmli PROPERTIES PREFIX "lib" OUTPUT_NAME kanmli)

add_executable(kanmli-ctl src/ctl.cpp)
target_link_libraries(kanmli-ctl PRIVATE kanmli_lib)
target_compile_options(kanmli-ctl PRIVATE -Wall -Wextra)
install(TARGETS kanmli-ctl DESTINATION "${CMAKE_INSTALL_BINDIR}")

install(TARGETS kanmli DESTINATION "${FCITX_INSTALL_ADDONDIR}")
install(FILES data/kanmli-addon.conf DESTINATION "${CMAKE_INSTALL_DATADIR}/fcitx5/addon" RENAME kanmli.conf)
install(FILES data/kanmli-im.conf DESTINATION "${CMAKE_INSTALL_DATADIR}/fcitx5/inputmethod" RENAME kanmli.conf)
install(FILES "${ROOT}/models/type3arabi.dat" "${ROOT}/data/default-words.tsv"
        DESTINATION "${CMAKE_INSTALL_DATADIR}/kanmli")

# --- Tests ---
# They need the Fcitx5 test modules and the model; install.sh turns them off.
option(KANMLI_TESTS "Build the tests" ON)
if(NOT KANMLI_TESTS)
  return()
endif()
enable_testing()
find_package(Fcitx5ModuleTestFrontend REQUIRED)
find_package(Fcitx5ModuleTestIM REQUIRED)
# The tests read the model and the word list from the checkout, and write nothing outside the build.
file(MAKE_DIRECTORY "${CMAKE_BINARY_DIR}/testdata" "${CMAKE_BINARY_DIR}/testing/addon" "${CMAKE_BINARY_DIR}/testing/inputmethod")
file(CREATE_LINK "${ROOT}/models/type3arabi.dat" "${CMAKE_BINARY_DIR}/testdata/type3arabi.dat" SYMBOLIC)
file(CREATE_LINK "${ROOT}/data/default-words.tsv" "${CMAKE_BINARY_DIR}/testdata/default-words.tsv" SYMBOLIC)
configure_file(data/kanmli-addon.conf "${CMAKE_BINARY_DIR}/testing/addon/kanmli.conf" COPYONLY)
configure_file(data/kanmli-im.conf "${CMAKE_BINARY_DIR}/testing/inputmethod/kanmli.conf" COPYONLY)

add_executable(addon_test tests/addon_test.cpp)
target_compile_definitions(addon_test PRIVATE KANMLI_BUILD_DIR="${CMAKE_BINARY_DIR}")
target_link_libraries(addon_test PRIVATE Fcitx5::Core Fcitx5::Config Fcitx5::Utils Fcitx5::Module::TestFrontend Fcitx5::Module::TestIM)
add_dependencies(addon_test kanmli)
add_test(NAME addon_test COMMAND addon_test)
set_tests_properties(addon_test PROPERTIES ENVIRONMENT
  "KANMLI_DATA=${CMAKE_BINARY_DIR}/testdata;KANMLI_HOME=${CMAKE_BINARY_DIR}/testhome;XDG_CONFIG_HOME=${CMAKE_BINARY_DIR}/testconf")

add_executable(composer_test tests/composer_test.cpp)
target_link_libraries(composer_test PRIVATE kanmli_lib)
add_test(NAME composer_test COMMAND composer_test)
set_tests_properties(composer_test PROPERTIES ENVIRONMENT "KANMLI_DATA=${CMAKE_BINARY_DIR}/testdata")

add_test(NAME ctl_test COMMAND "${CMAKE_CURRENT_SOURCE_DIR}/tests/ctl_test.sh" $<TARGET_FILE:kanmli-ctl>)
set_tests_properties(ctl_test PROPERTIES ENVIRONMENT "KANMLI_DATA=${CMAKE_BINARY_DIR}/testdata")
